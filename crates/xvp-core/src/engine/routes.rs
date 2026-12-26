//! Servers that have the same media.
//!
//! A manifest can name several. When one fails, playback goes on from another
//! one. A steering service can tell which one to prefer, and add copies of them.

use super::{Attempt, Failure, Outbox, Purpose, RequestId, list::Rendition};
use crate::{adaptive::Resource, address, json::Value};
use std::time::Duration;

/// Stay away from a server that failed for this long.
const PENALTY: Duration = Duration::from_secs(300);
/// A service that does not say when to ask again is asked this often.
const USUAL: Duration = Duration::from_secs(300);
/// The longest and the shortest time between two questions.
const PACE: (f64, f64) = (1.0, 86_400.0);
/// A service has no reason to list more than this.
const MAX_NAMES: usize = 32;
const MAX_COPIES: usize = 64;
const MAX_NAME: usize = 256;
const MAX_ANSWER: usize = 64 * 1024;
/// Where another server has the same, do not wait longer for the first byte.
pub(super) const SILENCE: Duration = Duration::from_secs(4);

/// One place to load a quality from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Route {
    /// Everything with this name comes from the same servers.
    pub pathway: String,
    /// The playlist of an HLS quality, or where each period of a DASH one is.
    pub addresses: Vec<String>,
}

/// A server that a steering service defines by another one.
struct Copy {
    name: String,
    original: String,
    host: Option<String>,
    parameters: Vec<(String, String)>,
}

/// Which servers to use, and which not.
#[derive(Default)]
pub(super) struct Routes {
    /// The preferred ones, the best first.
    priority: Vec<String>,
    copies: Vec<Copy>,
    /// Those that failed, and when to try them again.
    failed: Vec<(String, Duration)>,
    steering: Option<Steering>,
    /// Whether the application has another address for all of it.
    pub elsewhere: bool,
    /// Whether something can call for another server now.
    changed: bool,
}

struct Steering {
    server: String,
    dash: bool,
    attempt: Attempt,
}

impl Copy {
    fn read(value: &Value) -> Option<Self> {
        let replacement = value.get("URI-REPLACEMENT");
        let host = replacement.and_then(|r| name_of(r.get("HOST")?));
        let parameters = replacement.and_then(|r| r.get("PARAMS"));
        let parameters = parameters.map_or(&[][..], Value::members).iter();
        let parameters = parameters.filter_map(|(own, value)| {
            let value = address::encode(value.text()?);
            Some((address::encode(own), value))
        });
        Some(Self {
            name: name_of(value.get("ID")?)?,
            original: name_of(value.get("BASE-ID")?)?,
            host,
            parameters: parameters.take(MAX_NAMES).collect(),
        })
    }

    fn apply(&self, address: &str) -> String {
        let own = self.parameters.iter();
        let own: Vec<_> = own.map(|(k, v)| (k.as_str(), v.clone())).collect();
        let moved = self.host.as_deref();
        let moved = moved.and_then(|host| address::with_host(address, host));
        address::with_query(moved.as_deref().unwrap_or(address), &own)
    }
}

fn name_of(value: &Value) -> Option<String> {
    let text = value.text()?;
    (!text.is_empty() && text.len() <= MAX_NAME).then(|| text.to_owned())
}

impl Routes {
    /// Follow a steering service. Use this pathway until it answers. DASH can
    /// name several.
    pub fn steer(&mut self, server: String, pathway: &str, dash: bool, now: Duration) {
        if self.steering.is_none() {
            let names = pathway.split(' ').filter(|name| !name.is_empty());
            self.priority = names.map(str::to_owned).collect();
            self.changed = true;
            self.steering = Some(Steering {
                server,
                dash,
                attempt: Attempt::new(now),
            });
        }
    }

    /// When to do something.
    pub fn due(&self) -> Option<Duration> {
        let steering = self.steering.as_ref().and_then(|s| s.attempt.due());
        let back = self.failed.iter().map(|(_, until)| *until);
        back.chain(steering).min()
    }

    /// Let servers return after their penalty, and ask what to prefer.
    pub fn update(
        &mut self,
        pathway: Option<&str>,
        throughput: Option<u64>,
        out: &mut Outbox,
        now: Duration,
    ) {
        let before = self.failed.len();
        self.failed.retain(|(_, until)| *until > now);
        self.changed |= self.failed.len() != before;
        let Some(steering) = &mut self.steering else {
            return;
        };
        if steering.attempt.due().is_none_or(|at| at > now) {
            return;
        }
        let mut parameters = Vec::new();
        let (own, speed) = if steering.dash {
            ("_DASH_pathway", "_DASH_throughput")
        } else {
            ("_HLS_pathway", "_HLS_throughput")
        };
        if let Some(pathway) = pathway.or(self.priority.first().map(String::as_str)) {
            let quoted = format!("\"{pathway}\"");
            let pathway = if steering.dash { &quoted } else { pathway };
            parameters.push((own, address::encode(pathway)));
        }
        parameters.extend(throughput.map(|bits| (speed, bits.to_string())));
        let from = Resource {
            path: address::with_query(&steering.server, &parameters),
            range: None,
        };
        out.fetch(&mut steering.attempt, from, Purpose::Steering, None);
    }

    /// Qualities that are new have to find their server.
    pub fn check(&mut self) {
        self.changed = true;
    }

    /// Whether to bring every quality to its best server now.
    pub fn take_change(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    /// Take in the answer of the service. False if this was another request.
    pub fn answered(&mut self, id: RequestId, body: &[u8], from: &str, now: Duration) -> bool {
        let Some(steering) = &mut self.steering else {
            return false;
        };
        if steering.attempt.flight != Some(id) {
            return false;
        }
        steering.attempt = Attempt::new(now + USUAL);
        let text = std::str::from_utf8(body).ok();
        let answer = text.filter(|text| text.len() <= MAX_ANSWER);
        let answer = answer.and_then(Value::parse);
        let known = |answer: &Value| {
            let version = answer.get("VERSION").and_then(Value::number);
            version == Some(1.0)
        };
        let Some(answer) = answer.filter(known) else {
            return true;
        };
        if let Some(seconds) = answer.get("TTL").and_then(Value::number) {
            steering.attempt = Attempt::new(now + pace(seconds));
        }
        let moved = answer.get("RELOAD-URI").and_then(name_of);
        if let Some(moved) = moved.and_then(|moved| address::follow(from, &moved)) {
            steering.server = moved;
        }
        let copies = answer.get("PATHWAY-CLONES").map_or(&[][..], Value::items);
        for copy in copies.iter().filter_map(Copy::read) {
            let known = self.copies.iter().any(|old| old.name == copy.name);
            if !known && self.copies.len() < MAX_COPIES {
                self.copies.push(copy);
            }
        }
        let order = answer.get("PATHWAY-PRIORITY");
        let order = order.or_else(|| answer.get("SERVICE-LOCATION-PRIORITY"));
        let order = order.map_or(&[][..], Value::items).iter();
        let order: Vec<_> = order.filter_map(name_of).take(MAX_NAMES).collect();
        if !order.is_empty() {
            self.priority = order;
        }
        self.changed = true;
        true
    }

    /// The service did not answer. False if this was another request.
    pub fn failed(&mut self, id: RequestId, failure: Failure, now: Duration) -> bool {
        let Some(steering) = &mut self.steering else {
            return false;
        };
        let mine = steering.attempt.flight == Some(id);
        if mine {
            let wait = match failure {
                Failure::Busy { wait, .. } => pace(wait.as_secs_f64()),
                _ => USUAL,
            };
            steering.attempt = Attempt::new(now + wait);
            // It asks not to be asked again.
            if failure == Failure::Status(410) {
                self.steering = None;
            }
        }
        mine
    }

    fn is_open(&self, route: &Route) -> bool {
        self.failed.iter().all(|(name, _)| *name != route.pathway)
    }

    /// The best place to load a quality from. None if all of them failed.
    fn best(&self, routes: &[Route]) -> Option<usize> {
        let open = routes.iter().enumerate().filter(|(_, r)| self.is_open(r));
        let best = open.min_by_key(|(index, route)| {
            let rank = self.priority.iter().position(|name| *name == route.pathway);
            (rank.unwrap_or(usize::MAX), *index)
        });
        best.map(|(index, _)| index)
    }

    /// Whether another server has the same.
    pub fn spare(&self, rendition: &Rendition) -> bool {
        let others = rendition.routes.iter().enumerate();
        let mut others = others.filter(|(index, _)| *index != rendition.route);
        others.any(|(_, route)| self.is_open(route))
    }

    /// How long a server may be silent if another one can be asked.
    pub fn patience(&self, rendition: &Rendition) -> Option<Duration> {
        (self.elsewhere || self.spare(rendition)).then_some(SILENCE)
    }

    /// Leave the server of a quality. False if there is no other one.
    pub fn leave(&mut self, rendition: &Rendition, now: Duration) -> bool {
        let spare = self.spare(rendition);
        if let Some(route) = rendition.routes.get(rendition.route).filter(|_| spare) {
            self.failed.retain(|(name, _)| *name != route.pathway);
            self.failed.push((route.pathway.clone(), now + PENALTY));
            self.changed = true;
        }
        spare
    }

    /// Bring a quality to its best server. True if that is another one.
    pub fn guide(&self, rendition: &mut Rendition) -> bool {
        // One can be a copy of an earlier copy.
        for copy in &self.copies {
            rendition.copy_route(&copy.original, &copy.name, |address| copy.apply(address));
        }
        let best = self.best(&rendition.routes);
        best.is_some_and(|best| rendition.follow(best))
    }
}

/// How long to leave the service alone if it wants to be asked again after this
/// many seconds.
fn pace(seconds: f64) -> Duration {
    Duration::from_secs_f64(seconds.clamp(PACE.0, PACE.1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{Command, Quality};

    fn quality(names: &[&str]) -> Rendition {
        let routes = names.iter().map(|name| Route {
            pathway: (*name).to_owned(),
            addresses: vec![format!("https://{name}.test/list?b=2")],
        });
        Rendition {
            quality: Quality::default(),
            parts: Vec::new(),
            routes: routes.collect(),
            route: 0,
            absent: Vec::new(),
        }
    }

    #[test]
    fn a_server_that_failed_is_used_again_after_five_minutes() {
        let (mut routes, mut out) = (Routes::default(), Outbox::default());
        let mut quality = quality(&["a", "b"]);
        let minute = Duration::from_secs(60);
        assert_eq!(
            (routes.due(), routes.patience(&quality)),
            (None, Some(SILENCE))
        );
        assert!(routes.leave(&quality, minute) && routes.take_change());
        assert!(routes.guide(&mut quality) && !routes.guide(&mut quality));
        assert_eq!(quality.pathway(), Some("b"));
        // The last one is not left, however bad it is.
        assert!(!routes.leave(&quality, minute));
        assert_eq!(routes.patience(&quality), None);
        assert_eq!(routes.due(), Some(minute * 6));
        routes.update(None, None, &mut out, minute * 6 - SILENCE);
        assert!(!routes.take_change());
        routes.update(None, None, &mut out, minute * 6);
        assert!(routes.take_change() && routes.guide(&mut quality));
        assert_eq!((quality.pathway(), routes.due()), (Some("a"), None));
    }

    #[test]
    fn a_copy_has_the_host_and_the_parameters_that_the_service_names() {
        let (mut routes, mut out) = (Routes::default(), Outbox::default());
        routes.steer("https://s.test/ask".to_owned(), "a", false, Duration::ZERO);
        routes.update(Some("a"), Some(5_000), &mut out, Duration::ZERO);
        let Some(Command::Fetch { id, from, .. }) = out.commands.pop_front() else {
            panic!("the service is asked at once");
        };
        let expected = "https://s.test/ask?_HLS_pathway=a&_HLS_throughput=5000";
        assert_eq!(from.path, expected);
        let answer = br#"{"VERSION":1,"TTL":1e9,"PATHWAY-PRIORITY":["c"],"PATHWAY-CLONES":[
            {"BASE-ID":"a","ID":"c","URI-REPLACEMENT":{"HOST":"c.test:8","PARAMS":{"b":"3","t k":"x&y"}}},
            {"BASE-ID":"a","ID":"c","URI-REPLACEMENT":{"HOST":"late.test"}}]}"#;
        assert!(routes.answered(id, answer, expected, Duration::ZERO));
        let day = Duration::from_secs(86_400);
        assert_eq!(routes.due(), Some(day));
        let mut quality = quality(&["a", "b"]);
        assert!(routes.guide(&mut quality));
        let address = "https://c.test:8/list?b=3&t%20k=x%26y";
        assert_eq!(quality.routes[quality.route].addresses, [address]);
        // It does not work for a while, and then asks to be left alone.
        for (at, status, next) in [(day, 503, Some(day + USUAL)), (day * 2, 410, None)] {
            routes.update(Some("c"), None, &mut out, at);
            let Some(Command::Fetch { id, .. }) = out.commands.pop_front() else {
                panic!("the service is asked again");
            };
            assert!(routes.failed(id, Failure::Status(status), at));
            assert_eq!(routes.due(), next);
        }
    }
}
