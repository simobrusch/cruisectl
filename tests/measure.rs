//! Only for a measurement, never merged.
use std::io::Write;
use std::process::Command;
use std::time::Instant;

#[test]
fn measure() {
    let mut out = String::new();
    for place in ["/tmp", "/dev/shm"] {
        let dir = tempfile::TempDir::new_in(place).expect("dir");
        let t = Instant::now();
        for i in 0..200 {
            let mut f = std::fs::File::create(dir.path().join(i.to_string())).expect("f");
            f.write_all(&[7; 500]).expect("w");
            f.sync_all().expect("s");
        }
        out += &format!("{place} fsync {:?}\n", t.elapsed() / 200);
        for sync in ["1", "0"] {
            let repo = dir.path().join(format!("repo{sync}"));
            std::fs::create_dir(&repo).expect("dir");
            let git = |words: &[&str]| {
                let out = Command::new("git").args(words).current_dir(&repo)
                    .env("GIT_TEST_FSYNC", sync).env("HOME", dir.path())
                    .args([] as [&str; 0]).output().expect("git");
                assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
            };
            git(&["init", "-q"]);
            let t = Instant::now();
            for i in 0..50 {
                std::fs::write(repo.join("a"), format!("{i}")).expect("w");
                git(&["add", "a"]);
                git(&["-c", "user.name=a", "-c", "user.email=a@example.com", "commit", "-qm", "a"]);
            }
            out += &format!("{place} add+commit sync={sync} {:?}\n", t.elapsed() / 50);
            let t = Instant::now();
            for _ in 0..50 { git(&["-c", "core.fsync=committed,reference", "update-ref", "refs/heads/x", "HEAD"]); git(&["update-ref", "-d", "refs/heads/x"]); }
            out += &format!("{place} 2 update-ref sync={sync} {:?}\n", t.elapsed() / 50);
            let t = Instant::now();
            for _ in 0..50 { git(&["rev-parse", "HEAD"]); }
            out += &format!("{place} rev-parse {:?}\n", t.elapsed() / 50);
        }
    }
    let cpu = std::fs::read_to_string("/proc/cpuinfo").expect("cpu");
    out += cpu.lines().find(|l| l.starts_with("model name")).unwrap_or("");
    out += &format!("\n{:?}\n", std::thread::available_parallelism());
    for args in [["df", "-hT"], ["free", "-m"]] { out += &String::from_utf8_lossy(&Command::new(args[0]).arg(args[1]).output().expect("x").stdout); }
    panic!("{out}");
}
