use std::io::{self, Write as _};
use std::process::{Command, ExitCode};

use drover_release::{History, run};

struct Repo(String);

impl Repo {
    fn git(&self, args: &[&str]) -> Option<String> {
        let run = Command::new("git").arg("-C").arg(&self.0).args(args).output().ok()?;
        let said = String::from_utf8(run.stdout).ok()?;
        run.status.success().then(|| said.trim().to_owned())
    }
}

impl History for Repo {
    fn commit(&self, rev: &str) -> Option<String> {
        self.git(&["rev-parse", "--verify", "-q", rev])
    }

    fn is_ancestor(&self, older: &str, newer: &str) -> bool {
        self.git(&["merge-base", "--is-ancestor", older, newer]).is_some()
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    run(&args, |source| Repo(source.to_owned()), &mut io::stdout()).map_or_else(
        |err| {
            writeln!(io::stderr(), "drover-release: {err}").ok();
            ExitCode::FAILURE
        },
        ExitCode::from,
    )
}
