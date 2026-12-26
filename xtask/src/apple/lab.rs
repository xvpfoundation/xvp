//! Private test server lifetime for clean Apple builds. The media-only server
//! does not depend on a web distribution or a running browser.
use super::{Result, command};
use std::{
    io::{BufRead, BufReader},
    process::{Child, Stdio},
};

pub(super) struct Server(Child);
impl Server {
    pub fn start(sustained: bool) -> Result<Self> {
        let mut server = command("node");
        server.args(["lab/shared/server.mjs", "--media-only"]);
        if sustained {
            server.arg("--4k60");
        }
        let mut child = Self(server.stdout(Stdio::piped()).spawn()?);
        let output = child.0.stdout.take().ok_or("Missing server output")?;
        for line in BufReader::new(output).lines() {
            let line = line?;
            if line == "XVP_MEDIA_READY" {
                return Ok(child);
            }
            println!("{line}");
        }
        Err("Loopback harness failed to start. Check FFmpeg and port 5185.".into())
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
