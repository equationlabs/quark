//! Shared black-box E2E test harness for Quark desktop UI regression tests.
//!
//! All tests interact strictly through the public `quark_ui` launch surface,
//! real GPUI headless windows (`TestWindowExt`), real temporary Git repos,
//! isolated `TempDir` data/settings directories, and a scripted `GhCommandRunner`.
#![allow(dead_code, clippy::expect_used, clippy::unwrap_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use git2::{Repository, RepositoryInitOptions, Signature};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, AppContext as _, TestAppContext};
use quark_github::{GhCommandOutput, GhCommandRunner, GithubError};
use quark_ui::{
    LaunchConfig, QuarkEnv, SharedGhRunner, init_app, open_welcome_window, open_workspace_window,
};
use tempfile::TempDir;

/// Real temporary Git repository for black-box UI E2E tests.
pub struct TempGitRepo {
    dir: TempDir,
}

impl TempGitRepo {
    /// Creates a new Git repository on `main` with an initial commit containing
    /// `README.md`, `src/lib.rs`, and `src/main.rs`.
    pub fn new() -> Self {
        let dir = TempDir::new().expect("create temp git repo dir");
        let mut opts = RepositoryInitOptions::new();
        opts.initial_head("main");
        let repo = Repository::init_opts(dir.path(), &opts).expect("init git repo");

        {
            let mut config = repo.config().expect("open repo config");
            config
                .set_str("user.name", "Quark E2E")
                .expect("set user.name");
            config
                .set_str("user.email", "e2e@equationlabs.io")
                .expect("set user.email");
        }

        let this = Self { dir };
        this.write_file("README.md", "# Quark Demo\n\nInitial readme content.\n");
        this.write_file(
            "src/lib.rs",
            "pub fn greet(name: &str) -> String {\n    format!(\"Hello, {name}!\")\n}\n",
        );
        this.write_file(
            "src/main.rs",
            "fn main() {\n    println!(\"{}\", demo::greet(\"Quark\"));\n}\n",
        );
        this.commit_all("chore: initial commit");
        this
    }

    pub fn root(&self) -> PathBuf {
        fs::canonicalize(self.dir.path()).unwrap_or_else(|_| self.dir.path().to_path_buf())
    }

    pub fn write_file(&self, rel: &str, contents: &str) {
        let abs = self.dir.path().join(rel);
        if let Some(parent) = abs.parent() {
            fs::create_dir_all(parent).expect("create parent dirs");
        }
        fs::write(&abs, contents).expect("write repo file");
    }

    pub fn read_file(&self, rel: &str) -> String {
        fs::read_to_string(self.dir.path().join(rel)).expect("read repo file")
    }

    pub fn commit_all(&self, message: &str) {
        let repo = Repository::open(self.dir.path()).expect("open repo");
        let mut index = repo.index().expect("open index");
        index
            .add_all(["*"], git2::IndexAddOption::DEFAULT, None)
            .expect("stage all");
        index.write().expect("write index");
        let tree_id = index.write_tree().expect("write tree");
        let tree = repo.find_tree(tree_id).expect("find tree");
        let sig = Signature::now("Quark E2E", "e2e@equationlabs.io").expect("signature");
        let parent = repo.head().ok().and_then(|h| h.peel_to_commit().ok());
        let parents: Vec<&git2::Commit<'_>> = parent.iter().collect();
        repo.commit(Some("HEAD"), &sig, &sig, message, &tree, &parents)
            .expect("create commit");
    }

    pub fn create_branch(&self, name: &str) {
        let repo = Repository::open(self.dir.path()).expect("open repo");
        let head = repo.head().expect("head").peel_to_commit().expect("commit");
        repo.branch(name, &head, false).expect("create branch");
    }

    pub fn current_branch(&self) -> String {
        let repo = Repository::open(self.dir.path()).expect("open repo");
        repo.head()
            .expect("head")
            .shorthand()
            .unwrap_or("")
            .to_owned()
    }

    pub fn head_commit_summary(&self) -> String {
        let repo = Repository::open(self.dir.path()).expect("open repo");
        repo.head()
            .expect("head")
            .peel_to_commit()
            .expect("commit")
            .summary()
            .ok()
            .flatten()
            .unwrap_or("")
            .to_owned()
    }
}

/// Deterministic fake `gh` CLI adapter for black-box Pull Request E2E tests.
#[derive(Clone)]
pub struct ScriptedGhRunner {
    calls: Arc<Mutex<Vec<Vec<String>>>>,
    pr_list_json: String,
    pr_detail_json: String,
    pr_diff: String,
    pr_checks_json: String,
}

impl ScriptedGhRunner {
    pub fn with_sample_pr() -> Self {
        let pr_list_json = r#"{
          "data": {
            "repository": {
              "pullRequests": {
                "nodes": [
                  {
                    "id": "PR_42",
                    "number": 42,
                    "title": "Improve greeting formatting",
                    "url": "https://github.com/equationlabs/quark-demo/pull/42",
                    "isDraft": false,
                    "headRefName": "feat/greeting",
                    "baseRefName": "main",
                    "additions": 2,
                    "deletions": 1,
                    "changedFiles": 1,
                    "author": { "login": "alice" },
                    "reviewDecision": "REVIEW_REQUIRED",
                    "reviewThreads": {
                      "nodes": [
                        { "isResolved": false },
                        { "isResolved": false },
                        { "isResolved": true }
                      ]
                    }
                  }
                ]
              }
            }
          }
        }"#
        .to_owned();

        let pr_detail_json = r#"{
          "data": {
            "repository": {
              "pullRequest": {
                "id": "PR_42",
                "number": 42,
                "title": "Improve greeting formatting",
                "body": "Refines the greeting helper and adds tests.",
                "url": "https://github.com/equationlabs/quark-demo/pull/42",
                "isDraft": false,
                "headRefName": "feat/greeting",
                "baseRefName": "main",
                "additions": 2,
                "deletions": 1,
                "changedFiles": 1,
                "author": { "login": "alice" },
                "reviewDecision": "REVIEW_REQUIRED",
                "files": {
                  "nodes": [
                    { "path": "src/lib.rs", "viewerViewedState": "UNVIEWED" }
                  ]
                },
                "reviewThreads": {
                  "nodes": [
                    {
                      "id": "THREAD_HUMAN",
                      "isResolved": false,
                      "path": "src/lib.rs",
                      "line": 2,
                      "startLine": null,
                      "comments": {
                        "nodes": [
                          {
                            "id": "C_HUMAN_1",
                            "body": "Consider trimming whitespace from `name`.",
                            "url": "https://github.com/equationlabs/quark-demo/pull/42#discussion_r101",
                            "createdAt": "2026-12-10T10:00:00Z",
                            "author": { "__typename": "User", "login": "bob" }
                          }
                        ]
                      }
                    },
                    {
                      "id": "THREAD_BOT",
                      "isResolved": false,
                      "path": "src/lib.rs",
                      "line": 3,
                      "startLine": null,
                      "comments": {
                        "nodes": [
                          {
                            "id": "C_BOT_1",
                            "body": "Automated suggestion: add a doc comment.",
                            "url": "https://github.com/equationlabs/quark-demo/pull/42#discussion_r102",
                            "createdAt": "2026-12-10T10:05:00Z",
                            "author": { "__typename": "Bot", "login": "coderabbitai" }
                          }
                        ]
                      }
                    },
                    {
                      "id": "THREAD_RESOLVED",
                      "isResolved": true,
                      "path": "src/lib.rs",
                      "line": 1,
                      "startLine": null,
                      "comments": {
                        "nodes": [
                          {
                            "id": "C_RES_1",
                            "body": "Looks good now!",
                            "url": "https://github.com/equationlabs/quark-demo/pull/42#discussion_r103",
                            "createdAt": "2026-12-10T10:10:00Z",
                            "author": { "__typename": "User", "login": "bob" }
                          }
                        ]
                      }
                    }
                  ]
                }
              }
            }
          }
        }"#
        .to_owned();

        let pr_diff = "\
diff --git a/src/lib.rs b/src/lib.rs
index 1111111..2222222 100644
--- a/src/lib.rs
+++ b/src/lib.rs
@@ -1,3 +1,4 @@
 pub fn greet(name: &str) -> String {
-    format!(\"Hello, {name}!\")
+    let clean = name.trim();
+    format!(\"Hello, {clean}!\")
 }
"
        .to_owned();

        let pr_checks_json = r#"[
          {"name":"Core Tests","state":"SUCCESS","bucket":"pass","workflow":"CI"},
          {"name":"Clippy","state":"FAILURE","bucket":"fail","workflow":"CI"}
        ]"#
        .to_owned();

        Self {
            calls: Arc::new(Mutex::new(Vec::new())),
            pr_list_json,
            pr_detail_json,
            pr_diff,
            pr_checks_json,
        }
    }

    pub fn calls(&self) -> Vec<Vec<String>> {
        self.calls.lock().expect("lock gh calls").clone()
    }
}

impl GhCommandRunner for ScriptedGhRunner {
    fn run(&self, _working_dir: &Path, args: &[&str]) -> Result<GhCommandOutput, GithubError> {
        let owned: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
        self.calls
            .lock()
            .expect("lock gh calls")
            .push(owned.clone());

        let joined = owned.join(" ");
        let stdout = if joined.contains("repo view") {
            r#"{"nameWithOwner":"equationlabs/quark-demo"}"#.to_owned()
        } else if joined.contains("pr diff") {
            self.pr_diff.clone()
        } else if joined.contains("pr checks") {
            self.pr_checks_json.clone()
        } else if joined.contains("pullRequests(") {
            self.pr_list_json.clone()
        } else if joined.contains("pullRequest(number:") {
            self.pr_detail_json.clone()
        } else {
            // GraphQL mutations (`addPullRequestReview`, `markFileAsViewed`, etc.)
            "{}".to_owned()
        };

        Ok(GhCommandOutput {
            success: true,
            exit_code: Some(0),
            stdout,
            stderr: String::new(),
        })
    }
}

/// Isolated test environment (dedicated data dir + settings.json + fake `gh` runner).
pub struct IsolatedEnv {
    pub data_dir: TempDir,
    pub gh: ScriptedGhRunner,
}

impl IsolatedEnv {
    pub fn new() -> Self {
        Self {
            data_dir: TempDir::new().expect("create isolated data dir"),
            gh: ScriptedGhRunner::with_sample_pr(),
        }
    }

    pub fn data_path(&self) -> PathBuf {
        self.data_dir.path().to_path_buf()
    }

    pub fn settings_path(&self) -> PathBuf {
        self.data_dir.path().join("settings.json")
    }

    pub fn install(&self, cx: &mut TestAppContext) {
        let env = QuarkEnv::isolated(
            self.data_path(),
            self.settings_path(),
            SharedGhRunner::custom(self.gh.clone()),
        );
        cx.update(|cx| {
            cx.set_global(env);
            init_app(cx);
        });
    }
}

/// Opens the Welcome window through the production launcher and renders its first frame.
pub fn open_welcome(cx: &mut TestAppContext, focus_pr_input: bool) -> AnyWindowHandle {
    cx.update(|cx| open_welcome_window(focus_pr_input, cx));
    cx.run_until_parked();
    let handle = cx
        .windows()
        .into_iter()
        .last()
        .expect("welcome window opened");
    render_frame(cx, handle);
    handle
}

/// Opens a Workspace window through the production launcher and renders its first frame.
pub fn open_workspace(cx: &mut TestAppContext, config: LaunchConfig) -> AnyWindowHandle {
    cx.update(|cx| open_workspace_window(config, cx));
    cx.run_until_parked();
    let handle = cx
        .windows()
        .into_iter()
        .last()
        .expect("workspace window opened");
    render_frame(cx, handle);
    handle
}

/// Renders a frame on `handle` after parking pending tasks.
pub fn render_frame(cx: &mut TestAppContext, handle: AnyWindowHandle) {
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
    })
    .expect("render frame");
}

/// Polls until `predicate` returns `true` (pumping GPUI background tasks + frames),
/// or panics with `context` after `timeout`.
pub fn wait_until<F>(
    cx: &mut TestAppContext,
    handle: AnyWindowHandle,
    timeout: Duration,
    context: &str,
    mut predicate: F,
) where
    F: FnMut(&mut gpui_kit::Window, &mut gpui_kit::App) -> bool,
{
    let deadline = Instant::now() + timeout;
    loop {
        cx.run_until_parked();
        let ready = cx
            .update_window(handle, |_, window, cx| {
                window.render_frame(cx);
                predicate(window, cx)
            })
            .expect("update window while waiting");
        if ready {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for condition: {context}"
        );
        std::thread::sleep(Duration::from_millis(15));
    }
}
