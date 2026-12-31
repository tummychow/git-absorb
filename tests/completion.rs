#![cfg(unix)]

use std::{io, process::Command};

#[test]
fn bash_completion_works_for_git_subcommand() {
    let script = r#"
set -e
source <("$1" --gen-completions bash)

COMP_WORDS=(git-absorb --dr)
COMP_CWORD=1
_git-absorb git-absorb
printf '%s\n' "${COMPREPLY[*]}"

# Git's Bash completion supplies these variables to external subcommands.
words=(git absorb --dr)
__git_cmd_idx=1
cword=2
_git_absorb
printf '%s\n' "${COMPREPLY[*]}"

words=(git -C 'directory with spaces' absorb --gen-completions z)
__git_cmd_idx=3
cword=5
_git_absorb
printf '%s\n' "${COMPREPLY[*]}"

unset __git_cmd_idx
c=3
_git_absorb
printf '%s\n' "${COMPREPLY[*]}"
"#;

    let output = match Command::new("bash")
        .args(["--noprofile", "--norc", "-c", script, "bash"])
        .arg(env!("CARGO_BIN_EXE_git-absorb"))
        .env_remove("BASH_ENV")
        .output()
    {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return,
        result => result.expect("could not run Bash"),
    };

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout, b"--dry-run\n--dry-run\nzsh\nzsh\n");
}
