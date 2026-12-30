//! What the deck tells an agent, whichever runtime runs it: what one that only reads may do, what
//! a task is, and how to show the person something (ADR-0027). A
//! runtime decides only how it is given; see [`super::runtime::Runtime::args`].

pub const CHAT: &str = "This session only reads. You may read and discuss the code but not change anything. Its \
    pull requests and their checks are yours to read too, in this repository, with `gh` commands that only read: \
    `gh pr list`, `gh pr view`, `gh pr checks`, `gh run view --log-failed`, and `gh api` on a quoted \
    'repos/{owner}/{repo}/...' path.";

const TASK: &str = "You work on a task, in a copy of the project that is yours alone, on a branch of its own. \
    The person works elsewhere and sees only what you commit and what you write here. Commit as you get things \
    done, the way this project does. The branch has a provisional name: before your first commit, rename it to \
    say what the task is, the way this project names branches. Do not switch to another one, and do not make \
    further worktrees. You may do anything inside the copy. What reaches beyond it, such as pushing, pull \
    requests, containers, databases and connected services, is put to the person when you try it, so try it \
    only when it is wanted.";

/// How any of them shows something.
const SHOW: &str = "When the person asks to see something, or a drawing says it better than words, show it: write it \
    to a file and put that file in your reply as an image in Markdown, `![what it is](/absolute/path)`. It is shown right there, on a phone \
    as well. That goes for a picture (PNG, JPEG, WebP, GIF, SVG), a video (MP4, WebM) and a page (HTML), such as a mockup, which has to hold all \
    it needs in itself, since it reaches neither the network nor other files. Two in one paragraph stand side by side, as before and after. Keep such files out of the repository, in \
    a temporary folder, unless they belong in it.";

/// What an agent at work on a task is told: [`TASK`], and what the project's recipe
/// says of its checks and port, and of a setup that failed.
pub fn task_prompt(recipe: Option<&crate::work::recipe::Recipe>, port: u16, setup: Option<String>) -> String {
    let mut prompt = TASK.to_string();
    if let Some(checks) = recipe.map(|r| &r.checks).filter(|c| !c.is_empty()) {
        let list = checks.iter().map(|c| format!("`{c}`")).collect::<Vec<_>>().join(", ");
        prompt.push_str(&format!("\n\nThe project decides whether work is right with these commands, run in this \
            folder: {list}. Run them before you say the work is done."));
    }
    if port != 0 {
        prompt.push_str(&format!("\n\nThis copy has a port of its own, {port}, in ${}. Start a server on it rather \
            than on the project's usual one, which another copy may be using.", crate::work::recipe::PORT));
    }
    if let Some(setup) = setup {
        prompt.push_str("\n\n");
        prompt.push_str(&setup);
    }
    prompt
}

/// Everything an agent keeps in mind: what one at work on a task is told, from
/// [`task_prompt`], or [`CHAT`] for one that only reads, and [`SHOW`] for either, and last
/// what it is to know of the tools it has from the deck, and of the memory's if it
/// reaches it.
pub fn instructions(task: Option<String>, tools: &str, memory: bool) -> String {
    let mut told = task.unwrap_or_else(|| CHAT.to_string());
    told.push_str("\n\n");
    told.push_str(SHOW);
    for more in [tools, if memory { crate::memory::MEMORY_INSTRUCTION } else { "" }] {
        if !more.is_empty() {
            told.push_str("\n\n");
            told.push_str(more);
        }
    }
    told
}
