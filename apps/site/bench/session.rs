// Records data/session.json. Paste it at the end of crates/xvp-core/src/engine/tests.rs,
// set LENGTH there to 60_000 and PT20S to PT60S, and run:
//   PLAN="0:6,12:0.8,28:0,33:12" cargo test -p xvp-core --lib trace_of_one_session -- --nocapture

fn as_ms(t: Time) -> i64 { let (mut lo, mut hi) = (0, 200_000); while lo < hi { let mid = (lo + hi + 1) / 2; if ms(mid) <= t { lo = mid } else { hi = mid - 1 } } lo }

#[test]
fn trace_of_one_session() {
    use std::{cell::Cell, rc::Rc};
    // Megabits per second that the connection offers, from each second on. 0 is no connection.
    let plan: Vec<(u64, u64)> = std::env::var("PLAN").unwrap().split(',').map(|p| {
        let (at, rate) = p.split_once(':').unwrap();
        ((at.parse::<f64>().unwrap() * 1000.0) as u64, (rate.parse::<f64>().unwrap() * 1000.0) as u64)
    }).collect();
    let rate = { let plan = plan.clone(); move |now: u64| plan.iter().rev().find(|p| p.0 <= now).unwrap().1 };
    let clock = Rc::new(Cell::new(0));
    let (time, offered) = (clock.clone(), rate.clone());
    let mut host = Host::new(move |_, _| match offered(time.get()) { 0 => Err(Failure::Lost), r => Ok(r) });
    let page: Option<String> = std::env::var("PAGE").ok();
    let offered = rate.clone();
    let mut sent = false;
    host.trouble = Box::new(move |_, path, now| {
        if offered(now) == 0 { return Some(Failure::Lost); }
        if !sent && page.as_deref() == Some(path) { sent = true; return Some(Failure::Damaged); }
        None
    });
    host.open();
    host.send(Event::Play);
    let mut rows = Vec::new();
    while !host.over() {
        clock.set(host.now);
        host.step();
        // What was on its way when the connection went away is lost as well.
        if rate(host.now) == 0 && rate(host.now - STEP) != 0 {
            for t in &mut host.transfers { if t.ends > host.now { t.ends = host.now + STEP; t.result = Err(Failure::Lost); } }
        }
        assert!(host.now < 200_000);
        if host.now.is_multiple_of(100) {
            let at = as_ms(host.position);
            let held = as_ms(host.held_until(host.position)) - at;
            let number = (at / SEGMENT + 1).to_string();
            let quality = host.played.iter().rev().find_map(|p| p.strip_suffix(&format!("/{number}")).filter(|q| q.starts_with('v')).map(|q| q[1..].to_owned()));
            rows.push(format!("{},{},{},{},{},{:?}", host.now, rate(host.now), at, held, quality.unwrap_or_default(), host.status.last().unwrap()));
        }
    }
    println!("ms,kbit,position,held,quality,status\n{}", rows.join("\n"));
    let count = |f: fn(&Command) -> bool| host.commands.iter().filter(|c| f(c)).count();
    println!("# status {:?} error {:?} fetches {} cancels {}", host.status, host.error, count(|c| matches!(c, Command::Fetch { .. })), count(|c| matches!(c, Command::Cancel(_))));
    println!("# played {:?}", host.pictures());
}
