//! `rpw-ssh-falso`: an `ssh` for the tests of `agent-remote`. It takes the options and the
//! destination as `ssh` does, and runs on this machine the command line that would run on the
//! other one, read as a POSIX shell reads single quotes, or as `cmd.exe` reads double quotes when
//! the line starts with one (#906), with its input, output and errors.
//! What it was given goes, one argument a line, to the file of `RPW_SSH_FALSO_LOG`.
//!
//! With a folder `cargas` beside the program, it also stands for a fleet (#1215): asked for the load
//! of a machine, it answers with the file of the machine's name there, waits past every limit when the
//! file says `pendurado`, and fails as `ssh` does with no file. Called as `status --json` it is a
//! `tailscale`, and answers with `tailscale.json` beside it. The files are read at each call, so a test
//! changes them as it goes; a variable would not reach it, as `ravenrs-process` gives none to a child.

/// The words of a line of `cmd.exe` (#906): double quotes, a `""` inside them is one `"`, and
/// `%USERPROFILE%` is the home of this machine.
fn words_cmd(line: &str) -> Vec<String> {
    let home = std::env::var("HOME").unwrap_or_default();
    let line = line.replace("%USERPROFILE%", &home);
    let (mut words, mut word, mut quoted, mut any) = (Vec::new(), String::new(), false, false);
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                word.push('"');
            }
            '"' => {
                quoted = !quoted;
                any = true;
            }
            ' ' if !quoted => {
                if any || !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
                any = false;
            }
            other => word.push(other),
        }
    }
    if any || !word.is_empty() {
        words.push(word);
    }
    words
}

fn words(line: &str) -> Vec<String> {
    let (mut words, mut word, mut quoted, mut any) = (Vec::new(), String::new(), false, false);
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                quoted = !quoted;
                any = true;
            }
            '\\' if !quoted => {
                if let Some(next) = chars.next() {
                    word.push(next);
                }
            }
            ' ' if !quoted => {
                if any || !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
                any = false;
            }
            other => word.push(other),
        }
    }
    if any || !word.is_empty() {
        words.push(word);
    }
    words
}

fn fail(why: &str) -> ! {
    eprintln!("{why}");
    std::process::exit(255);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Ok(log) = std::env::var("RPW_SSH_FALSO_LOG") {
        let _ = std::fs::write(log, args.join("\n"));
    }
    let beside = std::env::current_exe().ok().and_then(|at| at.parent().map(std::path::Path::to_path_buf));
    let beside = beside.unwrap_or_default();
    if args == ["status", "--json"] {
        match std::fs::read_to_string(beside.join("tailscale.json")) {
            Ok(status) => print!("{status}"),
            Err(e) => fail(&format!("tailscale falso: {e}")),
        }
        return;
    }
    let Some(at) = args.iter().position(|a| a == "--") else {
        fail("ssh falso: falta -- antes do comando");
    };
    let line = args[at + 1..].join(" ");
    let loads = beside.join("cargas");
    if loads.is_dir() && (line.contains("loadavg") || line.contains("Win32_Processor")) {
        let destination = args[..at].last().map(String::as_str).unwrap_or_default();
        let host = destination.rsplit('@').next().unwrap_or_default();
        match std::fs::read_to_string(loads.join(host)) {
            Ok(answer) if answer.trim() == "pendurado" => {
                std::thread::sleep(std::time::Duration::from_secs(30));
                fail("ssh falso: pendurado");
            }
            Ok(answer) => print!("{answer}"),
            Err(_) => fail(&format!("ssh: Could not resolve hostname {host}")),
        }
        return;
    }
    // A line that starts with a double quote is one for `cmd.exe`, as `sistema = "windows"` makes.
    let words = if line.starts_with('"') { words_cmd(&line) } else { words(&line) };
    let Some((program, rest)) = words.split_first() else {
        fail("ssh falso: sem comando");
    };
    match std::process::Command::new(program).args(rest).status() {
        Ok(status) => std::process::exit(status.code().unwrap_or(255)),
        Err(e) => fail(&format!("ssh falso: {program}: {e}")),
    }
}
