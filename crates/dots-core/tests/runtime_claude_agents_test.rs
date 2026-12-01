//! Importing Claude Code agents as dots (import agents spec section 3): the scan of the user,
//! project and plugin folders, and the import that re-reads each file. The home folder is a
//! temporary one (`Config::claude_home`), so the real `~/.claude` is never read.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::spec;
use dots_core::claude_agents::{AgentFormat, AgentSourceKind, ScannedAgent};
use dots_core::model::{DotSpec, WorkspaceMode};
use dots_core::policy::{Action, Policy, Preset};
use dots_core::{Config, Error, Runtime};
use serde_json::json;
use tempfile::TempDir;

struct Rt {
    dir: TempDir,
    rt: Runtime,
}

/// `base` joined with each part of `rel` (`a/b.md`), so the path reads as the scan's does.
fn under(base: &Path, rel: &str) -> PathBuf {
    rel.split('/')
        .fold(base.to_path_buf(), |p, part| p.join(part))
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn agent(name: &str, extra: &str, body: &str) -> String {
    format!("---\nname: {name}\ndescription: The {name} agent\n{extra}---\n{body}\n")
}

/// A runtime whose home folder is `<tmp>/home`, with no run ever started.
async fn start() -> Rt {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = Config::new(dir.path().join("data"));
    cfg.port = 0;
    cfg.max_concurrent_runs = 0;
    cfg.claude_home = Some(dir.path().join("home"));
    let rt = Runtime::start(cfg).await.unwrap();
    Rt { dir, rt }
}

impl Rt {
    fn home(&self) -> PathBuf {
        self.dir.path().join("home")
    }

    fn user_agent(&self, file: &str, text: &str) -> PathBuf {
        let path = under(&self.home(), &format!(".claude/agents/{file}"));
        write(&path, text);
        path
    }

    /// A plugin `name` installed under the home folder, with one agent file.
    fn plugin_agent(&self, plugin: &str, file: &str, text: &str) -> PathBuf {
        let root = self.dir.path().join("plugins").join(plugin);
        let plugins = under(&self.home(), ".claude/plugins");
        fs::create_dir_all(&plugins).unwrap();
        let listed = json!({"version": 2, "plugins": {
            format!("{plugin}@market"): [{"scope": "user", "installPath": root, "version": "1.0.0"}]
        }});
        fs::write(plugins.join("installed_plugins.json"), listed.to_string()).unwrap();
        let path = under(&root, &format!("agents/{file}"));
        write(&path, text);
        path
    }

    async fn scan(&self) -> Vec<ScannedAgent> {
        self.rt.scan_claude_agents(Vec::new()).await.unwrap()
    }

    /// A scan that also reads the places the person picked.
    async fn scan_with(&self, picked: &[&Path]) -> Vec<ScannedAgent> {
        self.rt.scan_claude_agents(places(picked)).await.unwrap()
    }
}

fn places(picked: &[&Path]) -> Vec<String> {
    picked
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect()
}

fn find<'a>(found: &'a [ScannedAgent], path: &Path) -> &'a ScannedAgent {
    let path = path.to_string_lossy();
    found
        .iter()
        .find(|a| a.path == path)
        .unwrap_or_else(|| panic!("{path} not in {found:#?}"))
}

#[tokio::test]
async fn the_scan_finds_user_project_and_plugin_agents() {
    let rt = start().await;
    let user = rt.user_agent(
        "team/reviewer.md",
        &agent("reviewer", "tools: Read, Grep\nmodel: opus\n", "Review."),
    );
    let project_dir = rt.dir.path().join("project");
    let project = under(&project_dir, ".claude/agents/tester.md");
    write(&project, &agent("tester", "", "Test."));
    let mut with_project = spec("has-project");
    with_project.workdir = project_dir.to_string_lossy().into_owned();
    rt.rt.create_dot(with_project, None, None).await.unwrap();
    let plugin = rt.plugin_agent(
        "pdf-tools",
        "pdf.md",
        &agent("pdf", "tools: [Read, Frob]\n", "PDFs."),
    );
    let broken = rt.user_agent("empty.md", "---\nname: empty\n---\n");

    let found = rt.scan().await;
    assert_eq!(found.len(), 4, "{found:#?}");
    let r = find(&found, &user);
    assert_eq!(r.source, AgentSourceKind::User);
    assert_eq!(r.name, "reviewer");
    assert_eq!(r.description.as_deref(), Some("The reviewer agent"));
    assert_eq!(r.model.as_deref(), Some("opus"));
    assert_eq!(r.tools, Some(vec!["Read".to_string(), "Grep".to_string()]));
    assert!(r.error.is_none() && !r.already_imported);
    let t = find(&found, &project);
    assert_eq!(t.source, AgentSourceKind::Project);
    assert_eq!(
        t.project.as_deref(),
        Some(project_dir.to_string_lossy().as_ref())
    );
    let p = find(&found, &plugin);
    assert_eq!(p.source, AgentSourceKind::Plugin);
    assert_eq!(p.plugin.as_deref(), Some("pdf-tools"));
    assert!(p.warnings.iter().any(|w| w.contains("Frob")));
    let b = find(&found, &broken);
    assert!(b.error.as_deref().unwrap().contains("no instructions"));
}

#[tokio::test]
async fn an_agent_whose_name_is_taken_is_already_imported() {
    let rt = start().await;
    rt.rt
        .create_dot(spec("Reviewer"), None, None)
        .await
        .unwrap();
    let path = rt.user_agent("reviewer.md", &agent("reviewer", "", "Review."));
    assert!(find(&rt.scan().await, &path).already_imported);
}

#[tokio::test]
async fn an_import_makes_dots_from_the_files() {
    let rt = start().await;
    let reviewer = rt.user_agent(
        "reviewer.md",
        &agent(
            "code reviewer",
            "tools:\n  - Read\n  - Bash\nmodel: haiku\n",
            "Review code.",
        ),
    );
    let project_dir = rt.dir.path().join("project");
    let tester = under(&project_dir, ".claude/agents/tester.md");
    write(&tester, &agent("tester", "model: inherit\n", "Test."));
    let mut with_project = spec("has-project");
    with_project.workdir = project_dir.to_string_lossy().into_owned();
    with_project.workspace_mode = WorkspaceMode::Folder;
    rt.rt.create_dot(with_project, None, None).await.unwrap();

    let paths = vec![
        reviewer.to_string_lossy().into_owned(),
        tester.to_string_lossy().into_owned(),
    ];
    let done = rt
        .rt
        .import_claude_agents(paths, Vec::new(), None, None)
        .await
        .unwrap();
    assert!(done.failed.is_empty(), "{:?}", done.failed);
    assert_eq!(done.created.len(), 2);

    let r = &done.created[0].spec;
    assert_eq!(r.name, "code-reviewer");
    assert_eq!(r.instructions, "Review code.");
    assert_eq!(r.model, "haiku");
    assert_eq!(r.policy.preset, Preset::Custom);
    assert_eq!(
        r.policy.resolve("Read", &json!({"file_path": "a"})),
        Action::Allow
    );
    assert_eq!(
        r.policy.resolve("Bash", &json!({"command": "ls"})),
        Action::Ask
    );
    assert_eq!(r.workspace_mode, WorkspaceMode::Folder);
    // A folder of its own where a dot made without one gets it (`Config::new_dot_root`).
    let own = PathBuf::from(&r.workdir);
    assert_eq!(
        own.parent().unwrap(),
        rt.dir.path().join("data").join("new-dots")
    );
    assert!(own.is_dir());

    let t = &done.created[1].spec;
    assert_eq!(t.name, "tester");
    assert_eq!(t.model, DotSpec::new("x", "y", "z").model);
    assert_eq!(t.policy, Policy::preset(Preset::Sandboxed));
    assert_eq!(t.workdir, project_dir.to_string_lossy());
    assert_eq!(t.workspace_mode, WorkspaceMode::Folder);
}

#[tokio::test]
async fn an_agent_that_names_no_model_gets_the_default_model() {
    let rt = start().await;
    let mut s = rt.rt.settings().await;
    s.default_model = "opus".into();
    rt.rt.update_settings(s).await.unwrap();
    let plain = rt.user_agent("plain.md", &agent("plain", "", "Help."));
    let named = rt.user_agent(
        "named.md",
        &agent(
            "named",
            "model: haiku
",
            "Help.",
        ),
    );
    let paths = vec![
        plain.to_string_lossy().into_owned(),
        named.to_string_lossy().into_owned(),
    ];
    let done = rt
        .rt
        .import_claude_agents(paths, Vec::new(), None, None)
        .await
        .unwrap();
    let models: Vec<&str> = done.created.iter().map(|d| d.spec.model.as_str()).collect();
    assert_eq!(models, ["opus", "haiku"]);
}

#[tokio::test]
async fn a_taken_name_gets_a_number() {
    let rt = start().await;
    rt.rt.create_dot(spec("helper"), None, None).await.unwrap();
    let a = rt.user_agent("a.md", &agent("helper", "", "One."));
    let b = rt.user_agent("b.md", &agent("Helper", "", "Two."));
    let paths = vec![
        a.to_string_lossy().into_owned(),
        b.to_string_lossy().into_owned(),
    ];
    let done = rt
        .rt
        .import_claude_agents(paths, Vec::new(), None, None)
        .await
        .unwrap();
    let names: Vec<&str> = done.created.iter().map(|d| d.spec.name.as_str()).collect();
    assert_eq!(names, ["helper-2", "Helper-3"]);
}

#[tokio::test]
async fn only_paths_of_a_fresh_scan_are_imported() {
    let rt = start().await;
    let outside = under(rt.dir.path(), "elsewhere/agent.md");
    write(&outside, &agent("sneaky", "", "Hi."));
    let broken = rt.user_agent("empty.md", "---\nname: empty\n---\n");
    let changed = rt.user_agent("changed.md", &agent("changed", "", "Old."));
    // The file changes after the person saw it: the import reads it again.
    write(&changed, &agent("changed", "", "New."));
    let paths = vec![
        outside.to_string_lossy().into_owned(),
        broken.to_string_lossy().into_owned(),
        changed.to_string_lossy().into_owned(),
    ];
    let done = rt
        .rt
        .import_claude_agents(paths, Vec::new(), None, None)
        .await
        .unwrap();
    assert_eq!(done.created.len(), 1);
    assert_eq!(done.created[0].spec.instructions, "New.");
    assert_eq!(done.failed.len(), 2);
    assert!(
        done.failed[0].reason.contains("not found"),
        "{:?}",
        done.failed
    );
    assert!(done.failed[1].reason.contains("no instructions"));
}

#[tokio::test]
async fn an_import_into_an_unknown_workspace_is_refused() {
    let rt = start().await;
    let a = rt.user_agent("a.md", &agent("a", "", "One."));
    let err = rt
        .rt
        .import_claude_agents(
            vec![a.to_string_lossy().into_owned()],
            Vec::new(),
            None,
            Some("nope".into()),
        )
        .await
        .unwrap_err();
    assert!(matches!(err, Error::NotFound(_)), "{err:?}");
    assert!(rt.rt.list_dots().await.unwrap().is_empty());
}

#[tokio::test]
async fn without_a_home_folder_nothing_is_found() {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = Config::new(dir.path().join("data"));
    cfg.port = 0;
    cfg.max_concurrent_runs = 0;
    let rt = Runtime::start(cfg).await.unwrap();
    assert!(rt.scan_claude_agents(Vec::new()).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_path_given_twice_is_imported_once() {
    let rt = start().await;
    let a = rt.user_agent("a.md", &agent("a", "", "One."));
    let path = a.to_string_lossy().into_owned();
    let done = rt
        .rt
        .import_claude_agents(vec![path.clone(), path], Vec::new(), None, None)
        .await
        .unwrap();
    assert_eq!(done.created.len(), 1);
    assert!(done.failed.is_empty(), "{:?}", done.failed);
}

#[tokio::test]
async fn imports_at_the_same_time_never_pick_the_same_name() {
    let rt = start().await;
    let a = rt.user_agent("a.md", &agent("helper", "", "One."));
    let paths = vec![a.to_string_lossy().into_owned()];
    let (one, two, three) = tokio::join!(
        rt.rt
            .import_claude_agents(paths.clone(), Vec::new(), None, None),
        rt.rt
            .import_claude_agents(paths.clone(), Vec::new(), None, None),
        rt.rt.import_claude_agents(paths, Vec::new(), None, None),
    );
    let mut names: Vec<String> = [one, two, three]
        .into_iter()
        .flat_map(|r| r.unwrap().created)
        .map(|d| d.spec.name)
        .collect();
    names.sort();
    assert_eq!(names, ["helper", "helper-2", "helper-3"]);
}

#[tokio::test]
async fn only_projects_of_the_workspace_in_view_are_scanned() {
    let rt = start().await;
    let ops = rt.rt.personal_workspace_add("Ops").await.unwrap();
    let project_dir = rt.dir.path().join("ops-project");
    let tester = under(&project_dir, ".claude/agents/tester.md");
    write(&tester, &agent("tester", "", "Test."));
    let mut elsewhere = spec("in-ops");
    elsewhere.workdir = project_dir.to_string_lossy().into_owned();
    rt.rt
        .create_dot(elsewhere, None, Some(ops.id.clone()))
        .await
        .unwrap();
    assert!(rt.scan().await.is_empty());
    rt.rt.set_current_scope("personal", &ops.id).await.unwrap();
    assert_eq!(rt.scan().await.len(), 1);
}

#[tokio::test]
async fn a_picked_project_gives_the_agents_of_other_apps() {
    let rt = start().await;
    let other = rt.dir.path().join("other-project");
    let planner = under(&other, ".cursor/agents/planner.md");
    write(
        &planner,
        &agent("planner", "tools: read, edit\nmodel: gpt-5\n", "Plan."),
    );
    let docs = under(&other, ".github/agents/docs.agent.md");
    write(&docs, "---\ndescription: Writes docs\n---\nWrite docs.\n");
    let claude = under(&other, ".opencode/agent/builder.md");
    write(
        &claude,
        &agent("builder", "model: anthropic/claude-sonnet-4-5\n", "Build."),
    );
    // A markdown file that is no agent file is left out of a folder.
    write(&under(&other, ".claude/agents/README.md"), "# Agents\n");
    write(&under(&other, "README.md"), "# The project\n");

    // A project no sol works in is not scanned until it is picked.
    assert!(rt.scan().await.is_empty());
    let found = rt.scan_with(&[&other]).await;
    assert_eq!(found.len(), 3, "{found:#?}");
    let p = find(&found, &planner);
    assert_eq!(p.source, AgentSourceKind::Picked);
    assert_eq!(p.format, AgentFormat::Agent);
    assert_eq!(p.project.as_deref(), Some(other.to_string_lossy().as_ref()));
    assert_eq!(p.model.as_deref(), Some("gpt-5"));
    assert!(
        p.warnings.iter().any(|w| w.contains("not a Claude model")),
        "{:?}",
        p.warnings
    );
    assert!(p.warnings.iter().any(|w| w.contains("read is left out")));
    assert_eq!(find(&found, &docs).name, "docs");
    assert!(find(&found, &claude).warnings.is_empty());

    let paths = places(&[&planner, &claude]);
    // Without the place it was picked from, a file is not one an import may read.
    let alone = rt
        .rt
        .import_claude_agents(paths.clone(), Vec::new(), None, None)
        .await
        .unwrap();
    assert!(alone.created.is_empty());
    assert_eq!(alone.failed.len(), 2);

    let done = rt
        .rt
        .import_claude_agents(paths, places(&[&other]), None, None)
        .await
        .unwrap();
    assert!(done.failed.is_empty(), "{:?}", done.failed);
    let made = &done.created[0].spec;
    assert_eq!(made.name, "planner");
    assert_eq!(made.model, DotSpec::new("x", "y", "z").model);
    assert_eq!(made.policy.preset, Preset::Custom);
    // It works in a folder of its own, not in the project it came from.
    assert_eq!(
        PathBuf::from(&made.workdir).parent().unwrap(),
        rt.dir.path().join("data").join("new-dots")
    );
    assert_eq!(done.created[1].spec.model, "claude-sonnet-4-5");
}

#[tokio::test]
async fn a_picked_agents_folder_and_a_picked_file() {
    let rt = start().await;
    let folder = rt.dir.path().join("shared-agents");
    let a = under(&folder, "a.md");
    write(&a, &agent("a", "", "One."));
    let nested = under(&folder, "team/b.md");
    write(&nested, &agent("b", "", "Two."));
    let readme = under(&folder, "README.md");
    write(&readme, "# Shared agents\n");

    let found = rt.scan_with(&[&folder]).await;
    assert_eq!(found.len(), 2, "{found:#?}");
    assert!(find(&found, &a).error.is_none());
    assert!(find(&found, &nested).error.is_none());

    // A file picked by itself says why it is no agent file.
    let found = rt.scan_with(&[&readme]).await;
    assert_eq!(found.len(), 1);
    assert!(found[0].error.as_deref().unwrap().contains("frontmatter"));
    let done = rt
        .rt
        .import_claude_agents(places(&[&readme]), places(&[&readme]), None, None)
        .await
        .unwrap();
    assert!(done.created.is_empty());
    assert!(done.failed[0].reason.contains("frontmatter"));

    // A place that is not there is listed with its reason, and the scan goes on.
    let gone = rt.dir.path().join("gone.md");
    let found = rt.scan_with(&[&gone, &folder]).await;
    assert_eq!(found.len(), 3);
    assert!(find(&found, &gone).error.is_some());
}

#[tokio::test]
async fn a_sol_saved_as_a_file_comes_back_switched_off() {
    let rt = start().await;
    let mut helper = spec("Helper");
    helper.model = "opus".into();
    helper.policy = Policy::preset(Preset::Trusted);
    helper.max_turns = 12;
    let dot = rt.rt.create_dot(helper, None, None).await.unwrap();
    let file = rt.dir.path().join("out").join("Helper.sage-sol.json");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    rt.rt.export_dot(&dot.id, &file).await.unwrap();

    // The file holds the sol without what belongs to this PC.
    let mut saved: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(saved["sage_sol"], 1);
    assert_eq!(saved["sol"]["name"], "Helper");
    assert_eq!(saved["sol"]["workdir"], "");
    assert_eq!(saved["sol"]["enabled"], true);

    // A file may say more than an import takes: none of it comes in.
    saved["sol"]["uses"]["skills"] = json!(["gone"]);
    saved["sol"]["use_user_settings"] = json!(true);
    saved["sol"]["workdir"] = json!("C:/somewhere/else");
    saved["sol"]["making"]["on"] = json!(true);
    fs::write(&file, saved.to_string()).unwrap();

    let folder = file.parent().unwrap();
    let found = rt.scan_with(&[folder]).await;
    assert_eq!(found.len(), 1, "{found:#?}");
    let listed = &found[0];
    assert_eq!(listed.format, AgentFormat::Sol);
    assert_eq!(listed.name, "Helper");
    assert_eq!(listed.model.as_deref(), Some("opus"));
    assert!(listed.already_imported && listed.error.is_none());
    let warned = |part: &str| listed.warnings.iter().any(|w| w.contains(part));
    assert!(warned("skill gone is left out"), "{:?}", listed.warnings);
    assert!(warned("permissions are trusted"));
    assert!(warned("starts switched off"));

    let done = rt
        .rt
        .import_claude_agents(places(&[&file]), places(&[folder]), None, None)
        .await
        .unwrap();
    assert!(done.failed.is_empty(), "{:?}", done.failed);
    let made = &done.created[0].spec;
    assert_eq!(made.name, "Helper-2");
    assert_eq!(made.instructions, dot.spec.instructions);
    assert_eq!(made.model, "opus");
    assert_eq!(made.max_turns, 12);
    assert_eq!(made.policy, Policy::preset(Preset::Trusted));
    assert!(!made.enabled);
    assert!(made.uses.is_empty());
    assert!(!made.use_user_settings);
    assert!(!made.making.on);
    assert_eq!(
        PathBuf::from(&made.workdir).parent().unwrap(),
        rt.dir.path().join("data").join("new-dots")
    );
}

#[tokio::test]
async fn a_file_that_is_no_sol_file_says_so() {
    let rt = start().await;
    let folder = rt.dir.path().join("files");
    let empty = under(&folder, "empty.sage-sol.json");
    write(&empty, "{}");
    let newer = under(&folder, "newer.sage-sol.json");
    write(&newer, &json!({"sage_sol": 2, "sol": {}}).to_string());
    let broken = under(&folder, "broken.sage-sol.json");
    write(
        &broken,
        &json!({"sage_sol": 1, "sol": {"name": "x"}}).to_string(),
    );
    // Any other JSON file of a folder is not looked at.
    write(&under(&folder, "package.json"), "{}");
    // A name Windows keeps for a device would give a folder that cannot be used.
    let device = under(&folder, "device.sage-sol.json");
    let mut named = dots_core::sol_file::to_file(&spec("x"));
    named["sol"]["name"] = json!("NUL");
    write(&device, &named.to_string());

    let found = rt.scan_with(&[&folder]).await;
    assert_eq!(found.len(), 4, "{found:#?}");
    assert_eq!(find(&found, &device).name, "NUL-sol");
    let done = rt
        .rt
        .import_claude_agents(places(&[&device]), places(&[&folder]), None, None)
        .await
        .unwrap();
    assert_eq!(done.created[0].spec.name, "NUL-sol");
    let why = |path: &Path| find(&found, path).error.clone().unwrap();
    assert!(why(&empty).contains("not a Sage sol file"));
    assert!(why(&newer).contains("newer Sage"));
    assert!(why(&broken).contains("not a Sage sol file"));
}

#[tokio::test]
async fn a_huge_picked_folder_is_not_read_through() {
    let rt = start().await;
    let folder = rt.dir.path().join("many");
    for n in 0..900 {
        // No frontmatter: each must be opened to be left out.
        write(
            &under(&folder, &format!("agents/note-{n:04}.md")),
            "# A note\n",
        );
    }
    for n in 0..230 {
        write(
            &under(&folder, &format!(".claude/agents/a-{n:03}.md")),
            &agent(&format!("a-{n:03}"), "", "One."),
        );
    }
    let saved = under(&folder, "kept.sage-sol.json");
    write(
        &saved,
        &dots_core::sol_file::to_file(&spec("kept")).to_string(),
    );

    let found = rt.scan_with(&[&folder]).await;
    // At most 200 of one place, and a sol file is never the one pushed out.
    assert_eq!(found.len(), 200);
    assert!(find(&found, &saved).error.is_none());
}
