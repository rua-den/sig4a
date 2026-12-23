use std::{
    env,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};
type R<T = ()> = Result<T, Box<dyn std::error::Error>>;
const PATCH:&str="diff --git a/hello.txt b/hello.txt\n--- a/hello.txt\n+++ b/hello.txt\n@@ -1 +1 @@\n-hello\n+hello from Claude Cloud\n";
const EXPECT: &[u8] = b"hello from Claude Cloud\n";
const WAIT: Duration = Duration::from_millis(150);
fn token() -> R<String> {
    let mut bytes = [0u8; 32];
    #[cfg(windows)]
    {
        #[link(name = "bcrypt")]
        extern "system" {
            fn BCryptGenRandom(h: usize, ptr: *mut u8, n: u32, flags: u32) -> i32;
        }
        // System-preferred RNG writes exactly the provided buffer.
        if unsafe { BCryptGenRandom(0, bytes.as_mut_ptr(), 32, 2) } != 0 {
            return Err("Windows RNG unavailable".into());
        }
    }
    #[cfg(not(windows))]
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}
fn root() -> R<PathBuf> {
    #[cfg(windows)]
    let dir = PathBuf::from(env::var_os("LOCALAPPDATA").ok_or("Missing LOCALAPPDATA")?);
    #[cfg(not(windows))]
    let dir = env::temp_dir();
    let p = dir.join("ClaudeCodexRustDemo");
    fs::create_dir_all(&p)?;
    Ok(p)
}
fn new_run() -> R<PathBuf> {
    let d = root()?.join(&token()?[..16]);
    fs::create_dir(&d)?;
    println!("Folder {}", d.display());
    Ok(d)
}
fn cmd(name: &str) -> Command {
    let mut c = Command::new(name);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x08000000);
    }
    c.stdin(Stdio::null());
    c
}
fn git(p: &Path, args: &[&str]) -> R<Vec<u8>> {
    let mut g = cmd("git");
    for (key, _) in env::vars_os() {
        if key.to_string_lossy().to_uppercase().starts_with("GIT_") {
            g.env_remove(key);
        }
    }
    let out = g
        .current_dir(p)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .args([
            "-c",
            "core.autocrlf=false",
            "-c",
            "user.name=Bridge",
            "-c",
            "user.email=demo@example.invalid",
        ])
        .args(args)
        .output()
        .map_err(|e| format!("Git unavailable: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).to_string().into());
    }
    Ok(out.stdout)
}
fn setup(base: &Path) -> R {
    let d = base.join("demo");
    fs::create_dir(&d)?;
    git(base, &["init", "--bare", "sink.git"])?;
    git(&d, &["init", "-b", "main"])?;
    fs::write(d.join("hello.txt"), "hello\n")?;
    git(&d, &["add", "hello.txt"])?;
    git(&d, &["commit", "-m", "Fixture"])?;
    git(&d, &["checkout", "-b", "demo/claude"])?;
    Ok(())
}
fn apply(base: &Path) -> R {
    let d = base.join("demo");
    fs::write(base.join("demo.patch"), PATCH)?;
    git(&d, &["apply", "--check", "--index", "../demo.patch"])?;
    git(&d, &["apply", "--index", "../demo.patch"])?;
    if fs::read(d.join("hello.txt"))? != EXPECT {
        return Err("Fixture mismatch".into());
    }
    Ok(())
}
struct Process(Child);
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn codex(base: &Path) -> R<bool> {
    let log = File::create(base.join("codex.log"))?;
    let mut c = cmd("codex");
    #[cfg(windows)]
    if !cmd("where.exe").arg("codex.exe").output()?.status.success() {
        // Fixed arguments only. All review text goes through stdin.
        c = cmd("cmd.exe");
        c.args(["/d", "/c", "codex.cmd"]);
    }
    let mut p = Process(
        c.current_dir(base.join("demo"))
            .args([
                "exec",
                "--ephemeral",
                "--sandbox",
                "read-only",
                "--output-last-message",
                "../review.txt",
                "-",
            ])
            .stdin(Stdio::piped())
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()?,
    );
    p.0.stdin.take().ok_or("stdin")?.write_all(b"Review git diff --cached. Only approve if the sole change replaces hello with hello from Claude Cloud in hello.txt. Do not edit. Reply exactly PASS or FAIL.\n")?;
    let start = Instant::now();
    while start.elapsed().as_secs() < 180 {
        if let Some(s) = p.0.try_wait()? {
            return Ok(s.success() && fs::read_to_string(base.join("review.txt"))?.trim() == "PASS");
        }
        sleep(WAIT)
    }
    Err("Review timed out".into())
}
fn finish(base: &Path, review: fn(&Path) -> R<bool>) -> R {
    let d = base.join("demo");
    let tree = git(&d, &["write-tree"])?;
    if !review(base)? {
        return Err("REVIEW_BLOCKED. Check codex.log".into());
    }
    if tree != git(&d, &["write-tree"])? || !git(&d, &["diff", "--name-only"])?.is_empty() {
        return Err("Tree changed".into());
    }
    git(&d, &["commit", "-m", "Synthetic Cloud patch"])?;
    git(&d, &["push", "../sink.git", "HEAD:refs/heads/demo/claude"])?;
    if git(&base.join("sink.git"), &["show", "demo/claude:hello.txt"])? != EXPECT {
        return Err("Push mismatch".into());
    }
    Ok(())
}
fn validate(header: &str, key: &str) -> u16 {
    let mut lines = header.lines();
    if !matches!(
        lines.next(),
        Some("POST /demo HTTP/1.1" | "POST /demo HTTP/1.0")
    ) {
        return 404;
    }
    let (mut auth, mut len) = (false, false);
    for line in lines.filter(|s| !s.is_empty()) {
        let Some((n, v)) = line.split_once(':') else {
            return 400;
        };
        match n.to_ascii_lowercase().as_str() {
            "authorization" => {
                if auth || v.trim() != format!("Bearer {key}") {
                    return 401;
                }
                auth = true
            }
            "content-length" => {
                if len || v.trim() != PATCH.len().to_string() {
                    return 413;
                }
                len = true
            }
            "transfer-encoding" => return 400,
            _ => (),
        }
    }
    if !auth {
        401
    } else if !len {
        411
    } else {
        202
    }
}
fn receive(stream: &mut TcpStream, key: &str) -> R<u16> {
    let mut data = Vec::new();
    let start = Instant::now();
    while !data.ends_with(b"\r\n\r\n") {
        if data.len() >= 8192 || start.elapsed().as_secs() >= 4 {
            return Ok(400);
        }
        let mut b = [0];
        stream.read_exact(&mut b)?;
        data.push(b[0])
    }
    let code = validate(std::str::from_utf8(&data)?, key);
    if code != 202 {
        return Ok(code);
    }
    let mut payload = vec![0; PATCH.len()];
    stream.read_exact(&mut payload)?;
    Ok(if payload == PATCH.as_bytes() {
        202
    } else {
        422
    })
}
fn handle(mut s: TcpStream, key: &str, base: &Path) -> R<bool> {
    // Winsock may inherit nonblocking mode from the polling listener.
    s.set_nonblocking(false)?;
    let t = Some(Duration::from_secs(3));
    s.set_read_timeout(t)?;
    s.set_write_timeout(t)?;
    let code = receive(&mut s, key).unwrap_or(400);
    let result = if code == 202 { apply(base) } else { Ok(()) };
    let code = if result.is_err() { 500 } else { code };
    let msg = if code == 202 {
        "APPLIED_PENDING_REVIEW"
    } else {
        "REJECTED"
    };
    let body = format!(r#"{{"status":"{msg}"}}"#);
    let response=format!("HTTP/1.1 {code} Result\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len());
    // Rejections can leave body bytes queued. Send FIN and discard a bounded
    // remainder so closing the socket does not reset a valid HTTP reply.
    if s.write_all(response.as_bytes()).is_ok() {
        let _ = s.shutdown(std::net::Shutdown::Write);
        let until = Instant::now() + Duration::from_millis(500);
        let mut buf = [0; 1024];
        let mut remaining = 8192;
        while remaining > 0 {
            let Some(wait) = until.checked_duration_since(Instant::now()) else {
                break;
            };
            if wait.is_zero() || s.set_read_timeout(Some(wait)).is_err() {
                break;
            }
            match s.read(&mut buf[..remaining.min(1024)]) {
                Ok(0) | Err(_) => break,
                Ok(n) => remaining -= n,
            }
        }
    }
    result?;
    Ok(code == 202)
}
fn selftest(base: &Path) -> R {
    setup(base)?;
    let listener = TcpListener::bind("127.0.0.1:0")?;
    for (key, body, expected) in [
        ("bad", PATCH.to_string(), 401),
        ("test", format!("{PATCH}x"), 413),
        ("test", PATCH.replace("hello.txt", "other.txt"), 422),
        ("test", PATCH.to_string(), 202),
    ] {
        let mut client = TcpStream::connect(listener.local_addr()?)?;
        write!(client,"POST /demo HTTP/1.1\r\nAuthorization: Bearer {key}\r\nContent-Length: {}\r\n\r\n{body}",body.len())?;
        client.shutdown(std::net::Shutdown::Write)?;
        let accepted = handle(listener.accept()?.0, "test", base)?;
        let mut reply = String::new();
        client.set_read_timeout(Some(Duration::from_secs(5)))?;
        client
            .read_to_string(&mut reply)
            .map_err(|e| format!("HTTP {expected} response: {e}"))?;
        let msg = if expected == 202 {
            "APPLIED_PENDING_REVIEW"
        } else {
            "REJECTED"
        };
        if accepted != (expected == 202)
            || !reply.starts_with(&format!("HTTP/1.1 {expected} "))
            || !reply.ends_with(&format!(r#"{{"status":"{msg}"}}"#))
        {
            return Err("HTTP test failed".into());
        }
        println!("HTTP {expected} OK")
    }
    drop(listener);
    if finish(base, |_| Ok(false)).is_ok() || !git(&base.join("sink.git"), &["branch"])?.is_empty()
    {
        return Err("Review gate failed".into());
    }
    finish(base, |_| Ok(true))?;
    println!("PASS: simulated review, real local Git push verified");
    Ok(())
}
fn status(base: &Path, msg: &str) -> R {
    writeln!(
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(base.join("status.txt"))?,
        "{msg}"
    )?;
    Ok(())
}
fn url(text: &str) -> Option<String> {
    for word in text.split_whitespace() {
        if let Some(sub) = word
            .strip_prefix("https://")
            .and_then(|s| s.strip_suffix(".trycloudflare.com"))
        {
            if !sub.is_empty()
                && sub
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
            {
                return Some(format!("{word}/demo"));
            }
        }
    }
    None
}
fn stopped(base: &Path) -> bool {
    base.join("STOP").exists()
}
fn listen(base: &Path) -> R {
    setup(base)?;
    let listener = TcpListener::bind("127.0.0.1:0")?;
    listener.set_nonblocking(true)?;
    let log = File::create(base.join("tunnel.log"))?;
    let mut tunnel = Process(
        cmd("cloudflared")
            .args([
                "tunnel",
                "--url",
                &format!("http://{}", listener.local_addr()?),
            ])
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()
            .map_err(|e| format!("cloudflared unavailable: {e}"))?,
    );
    let now = Instant::now();
    let target = loop {
        if stopped(base) {
            return Err("Stopped".into());
        }
        if tunnel.0.try_wait()?.is_some() || now.elapsed().as_secs() >= 60 {
            return Err("Tunnel unavailable. See tunnel.log".into());
        }
        if let Some(x) = url(&fs::read_to_string(base.join("tunnel.log")).unwrap_or_default()) {
            break x;
        }
        sleep(WAIT)
    };
    let key = token()?;
    let prompt = include_str!("../template.txt")
        .replace("ENDPOINT", &target)
        .replace("AUTH_VALUE", &format!("Bearer {key}"))
        .replace("FIXTURE", PATCH);
    fs::write(base.join("prompt.tmp"), prompt)?;
    fs::rename(base.join("prompt.tmp"), base.join("PROMPT.txt"))?;
    status(base, &format!("WAITING {target} (15 min)"))?;
    let start = Instant::now();
    while start.elapsed().as_secs() < 900 && !stopped(base) {
        if tunnel.0.try_wait()?.is_some() {
            return Err("Tunnel exited".into());
        }
        match listener.accept() {
            Ok((s, _)) => {
                if handle(s, &key, base)? {
                    return Ok(());
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => sleep(WAIT),
            Err(e) => return Err(e.into()),
        }
    }
    Err("Stopped or expired".into())
}
fn worker(base: &Path) -> R {
    let res = listen(base);
    let _ = fs::remove_file(base.join("PROMPT.txt"));
    res?;
    status(base, "APPLIED. Tunnel closed. Codex reviewing.")?;
    finish(base, codex)?;
    status(base, "PASS. Local sink.git verified. No GitHub push.")
}
fn latest() -> R<PathBuf> {
    let id = fs::read_to_string(root()?.join("latest"))?;
    if id.len() != 16 || !id.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err("Invalid ID".into());
    }
    Ok(root()?.join(id))
}
fn show(base: &Path) -> R {
    println!(
        "{}\n{}",
        base.display(),
        fs::read_to_string(base.join("status.txt"))?
    );
    Ok(())
}
fn start() -> R {
    if let Ok(old) = latest() {
        if old.join("PROMPT.txt").exists() {
            show(&old)?;
            return Err("Already waiting. See PROMPT.txt or stop first.".into());
        }
    }
    println!("Public Cloudflare demo for one synthetic patch. Type YES only if authorized.");
    if read()? != "YES" {
        return Ok(());
    }
    let base = new_run()?;
    fs::write(
        root()?.join("latest"),
        base.file_name().unwrap().to_string_lossy().as_bytes(),
    )?;
    let mut c = Command::new(env::current_exe()?);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x08000000);
    }
    let log = File::create(base.join("worker.log"))?;
    let mut p = c
        .arg("worker")
        .arg(base.file_name().unwrap())
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        .spawn()?;
    println!("Starting. Wait for PROMPT.txt ...");
    for _ in 0..460 {
        let path = base.join("PROMPT.txt");
        if path.exists() {
            println!("Running in background. Paste PROMPT.txt into an authorized Claude Cloud session. You can close this menu.");
            #[cfg(windows)]
            {
                let _ = cmd("notepad.exe").arg(path).spawn();
            }
            return Ok(());
        }
        if p.try_wait()?.is_some() {
            return show(&base);
        }
        sleep(WAIT)
    }
    Err("See latest status and worker.log".into())
}
fn read() -> R<String> {
    let mut s = String::new();
    io::stdin().read_line(&mut s)?;
    Ok(s.trim().to_string())
}
fn dispatch(op: &str) -> R {
    match op {
        "1" | "test" => selftest(&new_run()?),
        "2" | "review" => {
            let b = new_run()?;
            setup(&b)?;
            apply(&b)?;
            finish(&b, codex)?;
            println!("PASS: Codex + local Git");
            Ok(())
        }
        "3" | "start" => start(),
        "4" | "status" => show(&latest()?),
        "5" | "stop" => {
            fs::write(latest()?.join("STOP"), "stop")?;
            println!("Stop requested for waiting receiver");
            Ok(())
        }
        "6" | "folder" => {
            let d = root()?;
            println!("{}", d.display());
            #[cfg(windows)]
            cmd("explorer.exe").arg(d).spawn()?;
            Ok(())
        }
        "worker" => {
            let b = latest()?;
            if env::args().nth(2).as_deref() != b.file_name().and_then(|x| x.to_str()) {
                return Err("Wrong ID".into());
            }
            if let Err(e) = worker(&b) {
                status(&b, &format!("ERROR {e}"))?;
                return Err(e);
            }
            Ok(())
        }
        _ => Err("Unknown option".into()),
    }
}
fn main() -> R {
    if let Some(op) = env::args().nth(1) {
        return dispatch(&op);
    }
    loop {
        println!("\nClaude - Codex Bridge   |   0.2.1   |   DEMO ONLY\n1  Local test (Git, simulated review)\n2  Test real Codex review\n3  Start background receiver + generate prompt\n4  Latest delivery status\n5  Stop waiting receiver\n6  Open data folder\n0  Exit menu (receiver stays active)");
        let op = read()?;
        if op.is_empty() || op == "0" {
            return Ok(());
        }
        if let Err(e) = dispatch(&op) {
            println!("ERROR: {e}")
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn endpoint() {
        assert_eq!(
            url("INF | https://abc-2.trycloudflare.com |").unwrap(),
            "https://abc-2.trycloudflare.com/demo"
        );
        assert!(url("https://abc.trycloudflare.com.evil").is_none());
    }
    #[test]
    fn invalid_headers() {
        let h = "POST /demo HTTP/1.1\r\nAuthorization: Bearer abc\r\n";
        assert_eq!(validate(h, "abc"), 411);
        for x in [
            "Transfer-Encoding: chunked",
            "Authorization: Bearer abc",
            "Content-Length: 0",
        ] {
            assert_ne!(
                validate(
                    &format!("{h}Content-Length: {}\r\n{x}\r\n", PATCH.len()),
                    "abc"
                ),
                202
            )
        }
    }
    #[test]
    fn fixture() {
        let d = new_run().unwrap();
        selftest(&d).unwrap();
        fs::remove_dir_all(d).unwrap();
    }
}
