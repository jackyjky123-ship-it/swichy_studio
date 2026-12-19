//! Bundled CutCode Studio video-editing skill for AI agents.
//!
//! The canonical skill source lives in the repository at
//! `skills/cutcode-video-editor/` and is embedded into the desktop binary via
//! `include_str!`. Before every agent run the files are materialized under
//! `<project>/.ai-editor/skills/cutcode-video-editor/`, and the prompt preamble
//! tells the provider CLI to read `CONTEXT.md` plus the skill before editing.
//!
//! The skill covers cutting/trimming/layering footage, Canvas2D motion
//! graphics, keyframes, templates, and what the FFmpeg exporter actually
//! renders (its preview-only limitations).

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Stable directory name / id of the bundled skill.
pub const SKILL_ID: &str = "cutcode-video-editor";
/// Location of the materialized skill inside a project, relative to its root.
pub const SKILL_RELATIVE_DIR: &str = ".ai-editor/skills/cutcode-video-editor";
/// Relative path of the top-level skill instructions.
pub const SKILL_ENTRY_RELATIVE: &str = ".ai-editor/skills/cutcode-video-editor/SKILL.md";
/// Relative path of the context snapshot written for every agent run.
pub const CONTEXT_ENTRY_RELATIVE: &str = ".ai-editor/CONTEXT.md";

/// Files bundled into the skill: `(relative_path_within_skill, content)`.
pub const SKILL_FILES: &[(&str, &str)] = &[
    (
        "SKILL.md",
        include_str!("../../../skills/cutcode-video-editor/SKILL.md"),
    ),
    (
        "references/footage-editing.md",
        include_str!("../../../skills/cutcode-video-editor/references/footage-editing.md"),
    ),
    (
        "references/motion-graphics.md",
        include_str!("../../../skills/cutcode-video-editor/references/motion-graphics.md"),
    ),
    (
        "references/keyframes.md",
        include_str!("../../../skills/cutcode-video-editor/references/keyframes.md"),
    ),
    (
        "references/templates-and-export.md",
        include_str!("../../../skills/cutcode-video-editor/references/templates-and-export.md"),
    ),
    (
        "references/troubleshooting.md",
        include_str!("../../../skills/cutcode-video-editor/references/troubleshooting.md"),
    ),
];

/// Absolute/relative path of a skill file inside `project_root`.
pub fn skill_file_path(project_root: &Path, relative_within_skill: &str) -> PathBuf {
    project_root
        .join(SKILL_RELATIVE_DIR)
        .join(relative_within_skill)
}

/// Materialize (or refresh) every bundled skill file under
/// `<project_root>/.ai-editor/skills/cutcode-video-editor/`.
///
/// Files are only rewritten when missing or changed. Writes go through a
/// sibling `.tmp` + rename so readers never see a partial file. Returns the
/// list of paths written.
pub fn ensure_project_skill_files(project_root: &Path) -> io::Result<Vec<PathBuf>> {
    let mut written = Vec::new();
    for (relative, content) in SKILL_FILES {
        let path = skill_file_path(project_root, relative);
        if write_if_changed(&path, content)? {
            written.push(path);
        }
    }
    Ok(written)
}

fn write_if_changed(path: &Path, content: &str) -> io::Result<bool> {
    if let Ok(existing) = fs::read_to_string(path) {
        if existing == content {
            return Ok(false);
        }
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let file_name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid skill path"))?
        .to_string_lossy();
    let tmp_path = path.with_file_name(format!("{file_name}.tmp"));
    {
        let mut file = fs::File::create(&tmp_path)?;
        file.write_all(content.as_bytes())?;
        file.sync_all()?;
    }
    if let Err(first_err) = fs::rename(&tmp_path, path) {
        // Windows does not replace an existing destination atomically. Retry
        // after removing the destination; keep the original error otherwise.
        if path.exists() && fs::remove_file(path).is_ok() {
            if let Err(second_err) = fs::rename(&tmp_path, path) {
                let _ = fs::remove_file(&tmp_path);
                return Err(second_err);
            }
        } else {
            let _ = fs::remove_file(&tmp_path);
            return Err(first_err);
        }
    }
    Ok(true)
}

/// Prompt preamble prepended to every user request sent to a provider CLI.
///
/// Provider CLIs only receive the prompt text via CLI arguments (they do not
/// automatically read `.ai-editor/CONTEXT.md`), so the bundled skill and
/// context paths must be referenced explicitly. The key invariants are also
/// stated inline so the agent can act correctly even before loading the
/// detailed reference files.
pub fn build_agent_prompt(user_prompt: &str) -> String {
    let request = user_prompt.trim();
    format!(
        "{preamble}\n\n---\n\nUser request:\n{request}",
        preamble = SKILL_PROMPT_PREAMBLE,
        request = request
    )
}

const SKILL_PROMPT_PREAMBLE: &str = concat!(
    "You are the AI video-editing agent embedded in CutCode Studio. ",
    "The current working directory is a CutCode Studio project folder (plain files; ",
    "the desktop studio watches the folder and updates its live preview).\n\n",
    "MANDATORY BEFORE EDITING:\n",
    "1. Read `.ai-editor/CONTEXT.md` for the live timeline snapshot, playhead/selection ",
    "context, template catalog, and any attached reference storyboard frames.\n",
    "2. Read `.ai-editor/skills/cutcode-video-editor/SKILL.md`, then load the relevant ",
    "reference under `.ai-editor/skills/cutcode-video-editor/references/`: ",
    "`footage-editing.md` (cut/trim/split/layer/pacing/audio/captions/reference workflow), ",
    "`motion-graphics.md` (Canvas2D module recipes and runtime contract), ",
    "`keyframes.md` (transform/prop/volume animation), ",
    "`templates-and-export.md` (built-in/custom templates and what the MP4 export supports), ",
    "`troubleshooting.md` (validation checklist and errors).\n\n",
    "KEY FACTS:\n",
    "- `project.json` is the camelCase timeline manifest. Tracks are `motion_gfx`, `b_cut`, ",
    "`a_cut`, `voice`; clips carry `id`, `trackId`, `kind`, `timelineStart`, `duration`, ",
    "`sourcePath`/`sourceIn`, `motionModule`/`props`, `volume`/`muted`/`fadeIn`/`fadeOut`, ",
    "`transform`, and `keyframes`. Keep it valid JSON and preserve existing ids.\n",
    "- `motion/<name>.ts` modules are self-contained Canvas2D code exporting ",
    "`export function render(ctx, state)`; no imports/React/DOM/network, no Math.random or ",
    "Date.now, deterministic from `state.time`/`state.progress`/`state.props`.\n",
    "- Times are seconds. Keyframe `time` and motion `state.time` are clip-local (0 = clip start).\n",
    "- Act on the files, don't just explain edits. Write `project.json` atomically (temp file + ",
    "rename), then report the files changed and the clip ids/time ranges touched.\n",
    "- Export facts: `motion_gfx` overlays and static `volume`/`fadeIn`/`fadeOut` are rendered ",
    "into the exported MP4; A/B clip transforms, A/B keyframes (including opacity crossfades), ",
    "and `volume` keyframes are preview-only. Use a short `motion_gfx` overlay for exported ",
    "transitions/frames."
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_skill_files_are_present_and_complete() {
        assert_eq!(SKILL_FILES.len(), 6);
        let skill = SKILL_FILES
            .iter()
            .find(|(path, _)| *path == "SKILL.md")
            .map(|(_, content)| *content)
            .expect("SKILL.md is bundled");
        assert!(skill.contains("name: cutcode-video-editor"));
        assert!(skill.contains("export function render"));
        assert!(skill.contains("project.json"));
        for reference in [
            "footage-editing.md",
            "motion-graphics.md",
            "keyframes.md",
            "templates-and-export.md",
            "troubleshooting.md",
        ] {
            assert!(skill.contains(reference), "SKILL.md should link {reference}");
            assert!(
                SKILL_FILES
                    .iter()
                    .any(|(path, content)| path.ends_with(reference) && !content.trim().is_empty()),
                "missing bundled reference {reference}"
            );
        }
        for (path, content) in SKILL_FILES {
            assert!(!content.trim().is_empty(), "bundled skill file {path} is empty");
        }
    }

    #[test]
    fn ensure_project_skill_files_writes_all_files_and_is_idempotent() {
        let temp = tempfile::tempdir().unwrap();
        let written = ensure_project_skill_files(temp.path()).unwrap();
        assert_eq!(written.len(), SKILL_FILES.len());

        for (relative, content) in SKILL_FILES {
            let path = skill_file_path(temp.path(), relative);
            assert!(path.is_file(), "missing {}", path.display());
            assert_eq!(fs::read_to_string(&path).unwrap(), *content);
            assert!(!path.with_extension("md.tmp").exists());
        }
        assert!(temp
            .path()
            .join(SKILL_ENTRY_RELATIVE)
            .is_file());

        // Second run does not rewrite unchanged files.
        let again = ensure_project_skill_files(temp.path()).unwrap();
        assert!(again.is_empty());

        // Stale content is refreshed.
        let entry = temp.path().join(SKILL_ENTRY_RELATIVE);
        fs::write(&entry, "stale").unwrap();
        let refreshed = ensure_project_skill_files(temp.path()).unwrap();
        assert_eq!(refreshed.len(), 1);
        assert!(fs::read_to_string(&entry).unwrap().contains("CutCode Studio"));
    }

    #[test]
    fn agent_prompt_includes_skill_paths_and_user_request() {
        let prompt = build_agent_prompt("  Cut the intro at 3.2s and add a caption  ");
        assert!(prompt.contains(SKILL_ENTRY_RELATIVE));
        assert!(prompt.contains(".ai-editor/skills/cutcode-video-editor/references/"));
        assert!(prompt.contains("CONTEXT.md"));
        assert!(prompt.contains("motion-graphics.md"));
        assert!(prompt.contains("footage-editing.md"));
        assert!(prompt.contains("export function render"));
        assert!(prompt.contains("User request:\nCut the intro at 3.2s and add a caption"));
        assert!(!prompt.contains("  Cut the intro at 3.2s"));
    }
}
