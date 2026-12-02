use std::path::PathBuf;
use std::process::{Command, Output};

struct Repository {
    directory: tempfile::TempDir,
    path: PathBuf,
}

impl Repository {
    fn prepare(reftable: bool) -> Option<Self> {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("repository");
        std::fs::create_dir(&path).unwrap();
        std::fs::write(directory.path().join("global.config"), "").unwrap();
        let repository = Self { directory, path };
        let mut command = repository.git_command();
        command.args(["init", "--initial-branch=master"]);
        if reftable {
            command.arg("--ref-format=reftable");
        }
        let output = command.output().unwrap();
        if !output.status.success()
            && reftable
            && output.status.code() == Some(129)
            && String::from_utf8_lossy(&output.stderr).contains("ref-format")
        {
            eprintln!("skipping reftable test: Git does not support --ref-format");
            return None;
        }
        assert_success(&output);
        repository.git(&["config", "user.name", "Nobody"]);
        repository.git(&["config", "user.email", "nobody@example.com"]);
        repository.git(&["mktree"]);
        repository.write("one\ntwo\n");
        repository.git(&["add", "file.txt"]);
        repository.git(&["commit", "-m", "initial"]);
        Some(repository)
    }

    fn environment(&self, command: &mut Command) {
        for name in [
            "GIT_DIR",
            "GIT_COMMON_DIR",
            "GIT_WORK_TREE",
            "GIT_INDEX_FILE",
            "GIT_OBJECT_DIRECTORY",
            "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        ] {
            command.env_remove(name);
        }
        command
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env(
                "GIT_CONFIG_GLOBAL",
                self.directory.path().join("global.config"),
            )
            .env("GIT_CONFIG_COUNT", "0")
            .env("GIT_SEQUENCE_EDITOR", ":")
            .env("GIT_EDITOR", ":");
    }

    fn git_command(&self) -> Command {
        let mut command = Command::new("git");
        self.environment(&mut command);
        command.current_dir(&self.path);
        command
    }

    fn git(&self, arguments: &[&str]) -> String {
        let output = run_command(self.git_command().args(arguments));
        String::from_utf8(output.stdout)
            .unwrap()
            .trim_end()
            .to_owned()
    }

    fn absorb_command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_git-absorb"));
        self.environment(&mut command);
        command.current_dir(&self.path);
        command
    }

    fn absorb(&self, arguments: &[&str]) -> Output {
        run_command(self.absorb_command().args(arguments))
    }

    fn write(&self, contents: &str) {
        std::fs::write(self.path.join("file.txt"), contents).unwrap();
    }

    fn stage(&self, contents: &str) {
        self.write(contents);
        self.git(&["add", "file.txt"]);
    }

    fn assert_reftable(&self) {
        assert_eq!(
            self.git(&["config", "--get", "extensions.refStorage"]),
            "reftable"
        );
        assert_eq!(self.git(&["rev-parse", "--show-ref-format"]), "reftable");
        assert_success(
            &self
                .git_command()
                .args(["fsck", "--no-dangling"])
                .output()
                .unwrap(),
        );
    }

    fn assert_fixup(&self, original: &str) {
        assert_eq!(self.git(&["log", "-1", "--format=%s"]), "fixup! initial");
        assert_eq!(self.git(&["rev-parse", "HEAD^"]), original);
        assert_eq!(self.git(&["rev-parse", "PRE_ABSORB_HEAD"]), original);
        assert_eq!(self.git(&["diff", "--cached"]), "");
        self.assert_reftable();
    }
}

fn assert_success(output: &Output) {
    assert!(
        output.status.success(),
        "command failed: {}\nstdout: {}\nstderr: {}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}

fn run_command(command: &mut Command) -> Output {
    let output = command.output().unwrap();
    assert_success(&output);
    output
}

#[test]
fn absorbs_reftable_repository() {
    let Some(repository) = Repository::prepare(true) else {
        return;
    };
    let original = repository.git(&["rev-parse", "HEAD"]);
    repository.stage("ONE\ntwo\n");
    repository.absorb(&[]);
    repository.assert_fixup(&original);
    assert_eq!(
        repository.git(&["reflog", "-1", "--format=%gs"]),
        "commit: fixup! initial"
    );
    assert_eq!(
        repository.git(&["symbolic-ref", "HEAD"]),
        "refs/heads/master"
    );
}

#[test]
fn absorbs_migrated_repository() {
    let repository = Repository::prepare(false).unwrap();
    let output = repository
        .git_command()
        .args(["refs", "migrate", "--ref-format=reftable"])
        .output()
        .unwrap();
    if !output.status.success()
        && String::from_utf8_lossy(&output.stderr).contains("not a git command")
    {
        eprintln!("skipping migration test: Git does not support git refs migrate");
        return;
    }
    assert_success(&output);
    let original = repository.git(&["rev-parse", "HEAD"]);
    repository.stage("ONE\ntwo\n");
    repository.absorb(&[]);
    repository.assert_fixup(&original);
}

#[test]
fn dry_run_preserves_refs_and_index() {
    let Some(repository) = Repository::prepare(true) else {
        return;
    };
    let original = repository.git(&["rev-parse", "HEAD"]);
    repository.stage("ONE\ntwo\n");
    let index = repository.git(&["write-tree"]);
    repository.absorb(&["--dry-run", "--and-rebase"]);
    assert_eq!(repository.git(&["rev-parse", "HEAD"]), original);
    assert_eq!(repository.git(&["write-tree"]), index);
    assert!(!repository
        .git_command()
        .args(["rev-parse", "--verify", "PRE_ABSORB_HEAD"])
        .output()
        .unwrap()
        .status
        .success());
    repository.assert_reftable();
}

#[test]
fn rebases_original_reftable_repository() {
    let Some(repository) = Repository::prepare(true) else {
        return;
    };
    let original = repository.git(&["rev-parse", "HEAD"]);
    repository.stage("ONE\ntwo\n");
    repository.absorb(&["--and-rebase"]);
    assert_eq!(repository.git(&["log", "--format=%s"]), "initial");
    assert_eq!(repository.git(&["show", "HEAD:file.txt"]), "ONE\ntwo");
    assert_eq!(repository.git(&["rev-parse", "PRE_ABSORB_HEAD"]), original);
    assert_eq!(repository.git(&["diff", "--cached"]), "");
    repository.assert_reftable();
}

#[test]
fn preserves_unstaged_changes() {
    let Some(repository) = Repository::prepare(true) else {
        return;
    };
    let original = repository.git(&["rev-parse", "HEAD"]);
    repository.stage("ONE\ntwo\n");
    repository.write("ONE\ntwo\nunstaged\n");
    repository.absorb(&[]);
    repository.assert_fixup(&original);
    assert_eq!(repository.git(&["show", "HEAD:file.txt"]), "ONE\ntwo");
    assert!(repository.git(&["diff"]).contains("+unstaged"));
}

#[test]
fn reads_absorb_configuration() {
    let Some(repository) = Repository::prepare(true) else {
        return;
    };
    repository.git(&["config", "absorb.autoStageIfNothingStaged", "true"]);
    repository.git(&["config", "absorb.createSquashCommits", "true"]);
    repository.write("ONE\ntwo\n");
    repository.absorb(&[]);
    assert_eq!(
        repository.git(&["log", "-1", "--format=%s"]),
        "squash! initial"
    );
    assert_eq!(repository.git(&["diff", "--cached"]), "");
    repository.assert_reftable();
}

#[test]
fn hides_commits_reachable_from_other_branches() {
    let Some(repository) = Repository::prepare(true) else {
        return;
    };
    let original = repository.git(&["rev-parse", "HEAD"]);
    repository.git(&["branch", "other"]);
    repository.stage("ONE\ntwo\n");
    repository.absorb(&[]);
    assert_eq!(repository.git(&["rev-parse", "HEAD"]), original);
    assert!(!repository.git(&["diff", "--cached"]).is_empty());
    repository.assert_reftable();
}

#[test]
fn resolves_base_using_git_reflogs() {
    let Some(repository) = Repository::prepare(true) else {
        return;
    };
    repository.stage("one\nTWO\n");
    repository.git(&["commit", "-m", "second"]);
    repository.stage("one\nTwo\n");
    repository.absorb(&["--base", "HEAD@{1}"]);
    assert_eq!(
        repository.git(&["log", "-1", "--format=%s"]),
        "fixup! second"
    );
    repository.assert_reftable();
}

#[test]
fn detached_head_requires_force_detach() {
    let Some(repository) = Repository::prepare(true) else {
        return;
    };
    repository.git(&["checkout", "--detach"]);
    repository.stage("ONE\ntwo\n");
    let output = repository.absorb_command().output().unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("--force-detach"));
    repository.assert_reftable();
}

#[test]
fn absorbs_detached_head() {
    let Some(repository) = Repository::prepare(true) else {
        return;
    };
    let original = repository.git(&["rev-parse", "HEAD"]);
    repository.git(&["checkout", "--detach"]);
    repository.git(&["branch", "-D", "master"]);
    repository.stage("ONE\ntwo\n");
    repository.absorb(&["--force-detach"]);
    repository.assert_fixup(&original);
    assert!(!repository
        .git_command()
        .args(["symbolic-ref", "--quiet", "HEAD"])
        .output()
        .unwrap()
        .status
        .success());
}

#[test]
fn discovers_repository_from_subdirectory() {
    let Some(repository) = Repository::prepare(true) else {
        return;
    };
    let original = repository.git(&["rev-parse", "HEAD"]);
    repository.stage("ONE\ntwo\n");
    let subdirectory = repository.path.join("subdirectory");
    std::fs::create_dir(&subdirectory).unwrap();
    run_command(repository.absorb_command().current_dir(subdirectory));
    repository.assert_fixup(&original);
}

#[test]
fn absorbs_linked_worktree() {
    let Some(repository) = Repository::prepare(true) else {
        return;
    };
    let original = repository.git(&["rev-parse", "HEAD"]);
    let worktree = repository.directory.path().join("worktree");
    run_command(
        repository
            .git_command()
            .args(["worktree", "add", "-b", "topic"])
            .arg(&worktree),
    );
    std::fs::write(worktree.join("file.txt"), "one\nTWO\n").unwrap();
    run_command(
        repository
            .git_command()
            .current_dir(&worktree)
            .args(["add", "file.txt"]),
    );
    run_command(
        repository
            .git_command()
            .current_dir(&worktree)
            .args(["commit", "-m", "second"]),
    );
    std::fs::write(worktree.join("file.txt"), "one\nTwo\n").unwrap();
    run_command(
        repository
            .git_command()
            .current_dir(&worktree)
            .args(["add", "file.txt"]),
    );
    run_command(repository.absorb_command().current_dir(&worktree).args([
        "--and-rebase",
        "--base",
        "master",
    ]));
    assert_eq!(repository.git(&["rev-parse", "master"]), original);
    assert_eq!(
        repository.git(&["log", "topic", "-1", "--format=%s"]),
        "second"
    );
    assert_eq!(repository.git(&["show", "topic:file.txt"]), "one\nTwo");
    repository.assert_reftable();
}

#[test]
fn uses_explicit_git_directory() {
    let Some(repository) = Repository::prepare(true) else {
        return;
    };
    let original = repository.git(&["rev-parse", "HEAD"]);
    repository.stage("ONE\ntwo\n");
    run_command(
        repository
            .absorb_command()
            .current_dir(repository.directory.path())
            .env("GIT_DIR", repository.path.join(".git"))
            .env("GIT_WORK_TREE", &repository.path),
    );
    repository.assert_fixup(&original);
}

#[test]
fn uses_alternate_index() {
    let Some(repository) = Repository::prepare(true) else {
        return;
    };
    let original = repository.git(&["rev-parse", "HEAD"]);
    let index = repository.directory.path().join("alternate-index");
    run_command(
        repository
            .git_command()
            .env("GIT_INDEX_FILE", &index)
            .args(["read-tree", "HEAD"]),
    );
    repository.write("ONE\ntwo\n");
    run_command(
        repository
            .git_command()
            .env("GIT_INDEX_FILE", &index)
            .args(["add", "file.txt"]),
    );
    run_command(repository.absorb_command().env("GIT_INDEX_FILE", &index));
    assert_eq!(repository.git(&["rev-parse", "HEAD^"]), original);
    assert_eq!(repository.git(&["show", "HEAD:file.txt"]), "ONE\ntwo");
    run_command(
        repository
            .git_command()
            .env("GIT_INDEX_FILE", &index)
            .args(["diff", "--cached", "--exit-code"]),
    );
    repository.assert_reftable();
}

#[test]
fn reads_packed_objects() {
    let Some(repository) = Repository::prepare(true) else {
        return;
    };
    let original = repository.git(&["rev-parse", "HEAD"]);
    repository.git(&["gc", "--prune=now"]);
    repository.stage("ONE\ntwo\n");
    repository.absorb(&[]);
    repository.assert_fixup(&original);
}

#[test]
fn reads_conditional_config_includes() {
    let Some(repository) = Repository::prepare(true) else {
        return;
    };
    let included = repository.directory.path().join("included.config");
    std::fs::write(&included, "[absorb]\ncreateSquashCommits = true\n").unwrap();
    let condition = format!(
        "includeIf.gitdir:{}.path",
        repository
            .path
            .join(".git")
            .canonicalize()
            .unwrap()
            .display()
    );
    run_command(
        repository
            .git_command()
            .args(["config", &condition])
            .arg(included),
    );
    assert_eq!(
        repository.git(&["config", "--get", "absorb.createSquashCommits"]),
        "true"
    );
    repository.stage("ONE\ntwo\n");
    repository.absorb(&[]);
    assert_eq!(
        repository.git(&["log", "-1", "--format=%s"]),
        "squash! initial"
    );
    repository.assert_reftable();
}

#[test]
fn reads_worktree_configuration() {
    let Some(repository) = Repository::prepare(true) else {
        return;
    };
    repository.git(&["config", "extensions.worktreeConfig", "true"]);
    repository.git(&["config", "--worktree", "absorb.createSquashCommits", "true"]);
    repository.stage("ONE\ntwo\n");
    repository.absorb(&[]);
    assert_eq!(
        repository.git(&["log", "-1", "--format=%s"]),
        "squash! initial"
    );
    repository.assert_reftable();
}

#[test]
fn groups_multiple_hunks_into_one_fixup() {
    let Some(repository) = Repository::prepare(true) else {
        return;
    };
    repository.stage("one\na\nb\nc\nd\ne\nf\ng\nh\ntwo\n");
    repository.git(&["commit", "-m", "second"]);
    repository.git(&["config", "absorb.oneFixupPerCommit", "true"]);
    let original = repository.git(&["rev-parse", "HEAD"]);
    repository.stage("one\nA\nb\nc\nd\ne\nf\ng\nH\ntwo\n");
    repository.absorb(&[]);
    assert_eq!(
        repository.git(&["log", "-1", "--format=%s"]),
        "fixup! second"
    );
    assert_eq!(repository.git(&["rev-parse", "HEAD^"]), original);
    assert_eq!(repository.git(&["diff", "--cached"]), "");
    repository.assert_reftable();
}

#[test]
fn resolves_annotated_tag_base() {
    let Some(repository) = Repository::prepare(true) else {
        return;
    };
    repository.git(&["tag", "-a", "base", "-m", "base"]);
    repository.stage("one\nTWO\n");
    repository.git(&["commit", "-m", "second"]);
    repository.stage("one\nTwo\n");
    repository.absorb(&["--base", "base"]);
    assert_eq!(
        repository.git(&["log", "-1", "--format=%s"]),
        "fixup! second"
    );
    repository.assert_reftable();
}

#[test]
fn no_staged_changes_does_not_update_refs() {
    let Some(repository) = Repository::prepare(true) else {
        return;
    };
    let original = repository.git(&["rev-parse", "HEAD"]);
    repository.absorb(&[]);
    assert_eq!(repository.git(&["rev-parse", "HEAD"]), original);
    assert!(!repository
        .git_command()
        .args(["rev-parse", "--verify", "PRE_ABSORB_HEAD"])
        .output()
        .unwrap()
        .status
        .success());
    repository.assert_reftable();
}

#[cfg(target_os = "linux")]
#[test]
fn supports_non_utf8_repository_paths() {
    use std::os::unix::ffi::OsStringExt;
    let Some(mut repository) = Repository::prepare(true) else {
        return;
    };
    let renamed = repository
        .directory
        .path()
        .join(std::ffi::OsString::from_vec(b"repository-\xff".to_vec()));
    std::fs::rename(&repository.path, &renamed).unwrap();
    repository.path = renamed;
    repository.stage("ONE\ntwo\n");
    repository.absorb(&[]);
    repository.assert_reftable();
}
