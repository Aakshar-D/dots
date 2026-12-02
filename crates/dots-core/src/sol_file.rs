//! A sol as a file (import agents spec section 9): what "Save as a file" writes and the import
//! dialog reads back, on this PC or another. The file holds the sol's settings and nothing that
//! belongs to one PC or one account: no folder, no granted variables, no right to make sols.

use std::path::Path;

use serde_json::{json, Value};

use crate::library::{LibraryKind, Uses};
use crate::model::{DotSpec, EngineKind, Making};
use crate::policy::Preset;
use crate::vault::Grants;

/// The file's version, under its `sage_sol` key.
pub const SOL_FILE_VERSION: u64 = 1;

/// How a sol file's name ends.
pub const SOL_FILE_SUFFIX: &str = ".sage-sol.json";

/// A sol file larger than this is not read.
pub const MAX_SOL_FILE_BYTES: u64 = 1024 * 1024;

const NOT_ONE: &str = "it is not a Sage sol file";

/// `spec` without what belongs to this PC or this account: the folder it works in, the
/// variables it was granted, its right to make sols and its use of the person's own Claude
/// settings.
fn portable(spec: &DotSpec) -> DotSpec {
    let mut spec = spec.clone();
    spec.workdir = String::new();
    spec.variables = Grants::default();
    spec.making = Making::default();
    spec.use_user_settings = false;
    spec
}

/// The file of the sol `spec`.
pub fn to_file(spec: &DotSpec) -> Value {
    json!({ "sage_sol": SOL_FILE_VERSION, "sol": portable(spec) })
}

/// Whether `path` is named as a sol file is.
pub fn is_sol_file(path: &Path) -> bool {
    path.file_name().is_some_and(|name| {
        name.to_string_lossy()
            .to_ascii_lowercase()
            .ends_with(SOL_FILE_SUFFIX)
    })
}

/// The sol the file at `path` holds, as an import makes it: switched off, with no folder yet
/// and nothing the file may not bring (`portable`), whatever the file says. The error is a
/// reason for the person.
pub fn read_sol_file(path: &Path) -> Result<DotSpec, String> {
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > MAX_SOL_FILE_BYTES {
        return Err("it is larger than 1 MiB".into());
    }
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let Ok(Value::Object(mut file)) = serde_json::from_str::<Value>(&text) else {
        return Err(NOT_ONE.into());
    };
    match file.get("sage_sol").and_then(Value::as_u64) {
        Some(SOL_FILE_VERSION) => {}
        Some(_) => return Err("it was saved by a newer Sage".into()),
        None => return Err(NOT_ONE.into()),
    }
    sol_from_value(file.remove("sol").ok_or(NOT_ONE)?)
}

/// The sol a file's `sol` value holds, as an import makes it (`read_sol_file`). An account's
/// kit carries its sols the same way.
pub fn sol_from_value(sol: Value) -> Result<DotSpec, String> {
    let spec: DotSpec = serde_json::from_value(sol).map_err(|_| NOT_ONE.to_string())?;
    let mut spec = portable(&spec);
    // What a file brings in runs by itself only once the person has looked.
    spec.enabled = false;
    // Everything but the folder, which the import gives it, must hold as for any sol.
    let mut checked = spec.clone();
    checked.workdir = ".".into();
    checked.validate().map_err(|e| e.to_string())?;
    Ok(spec)
}

/// Takes out of `spec` each Library item this PC's Library (`library`) does not have, and
/// gives what the person should know about the sol before they import it.
pub fn fit(spec: &mut DotSpec, library: &[(LibraryKind, String)]) -> Vec<String> {
    let mut notes = Vec::new();
    let Uses {
        mcp_servers,
        skills,
        plugins,
        context,
        apps,
    } = &mut spec.uses;
    let lists = [
        (LibraryKind::McpServer, mcp_servers),
        (LibraryKind::Skill, skills),
        (LibraryKind::Plugin, plugins),
        (LibraryKind::Context, context),
        (LibraryKind::App, apps),
    ];
    for (kind, names) in lists {
        names.retain(|name| {
            let has = library.iter().any(|(k, n)| *k == kind && n == name);
            if !has {
                notes.push(format!(
                    "The {} {name} is left out: your Library does not have it.",
                    kind.label()
                ));
            }
            has
        });
    }
    if matches!(spec.policy.preset, Preset::Trusted | Preset::Custom) {
        notes.push(format!(
            "Its permissions are {}: look at them before you turn it on.",
            spec.policy.preset.as_str()
        ));
    }
    if spec.engine == EngineKind::Local {
        notes.push(format!(
            "It runs on the local endpoint {}.",
            spec.endpoint_url.as_deref().unwrap_or_default()
        ));
    }
    notes.push(if spec.schedule.is_some() {
        "It starts switched off, with its schedule.".to_string()
    } else {
        "It starts switched off.".to_string()
    });
    notes
}
