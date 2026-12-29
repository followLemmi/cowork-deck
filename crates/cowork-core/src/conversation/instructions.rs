//! What the deck tells an agent, whichever runtime runs it: what a chat may do, what
//! a task is, and how to hand the person a plan or a task (ADR-0027, ADR-0029). A
//! runtime decides only how it is given; see [`super::runtime::Runtime::args`].

pub const CHAT: &str = "This is a chat. You may read and discuss the code but not change anything. Its \
    pull requests and their checks are yours to read too, in this repository, with `gh` commands that only read: \
    `gh pr list`, `gh pr view`, `gh pr checks`, `gh run view --log-failed`, and `gh api` on a quoted \
    'repos/{owner}/{repo}/...' path.\n\nWhen the person asks for a plan, or for the work to be broken into tasks, \
    end your reply with it in a fenced code block whose language is `plan`, holding JSON: {\"title\": the goal, \
    \"tasks\": [{\"title\": ..., \"brief\": what to build and how to tell it is done, \"after\": [the numbers, \
    counting from 1, of the tasks whose pull requests are to be merged before it starts]}]}. Make each task the size \
    of one pull request, in the order they are to be done. The person edits the plan and makes the tasks of it; \
    you cannot make them yourself.";

const TASK: &str = "You work on a task, in a copy of the project that is yours alone, on a branch of its own. \
    The person works elsewhere and sees only what you commit and what you write here. Commit as you get things \
    done, the way this project does. The branch has a provisional name: before your first commit, rename it to \
    say what the task is, the way this project names branches. Do not switch to another one, and do not make \
    further worktrees. You may do anything inside the copy. What reaches beyond it, such as pushing, pull \
    requests, containers, databases and connected services, is put to the person when you try it, so try it \
    only when it is wanted.";

/// What every agent is told of the tasks it notices along the way (ADR-0029).
const FILE_TASK: &str = "When the person asks you to make a task of something, as an aside to what you are \
    doing, end your reply with it in a fenced code block whose language is `task`, holding JSON: {\"title\": ..., \
    \"brief\": what to build and how to tell it is done}. The person sees a card and makes the task with one \
    click; nothing starts, and you go on with what you were doing. You cannot make it yourself.";

/// How any of them shows something.
const SHOW: &str = "When the person asks to see something, or a drawing says it better than words, show it: write it \
    to a file and put that file in your reply as an image in Markdown, `![what it is](/absolute/path)`. It is shown right there, on a phone \
    as well. That goes for a picture (PNG, JPEG, WebP, GIF, SVG), a video (MP4, WebM) and a page (HTML), such as a mockup, which has to hold all \
    it needs in itself, since it reaches neither the network nor other files. Two in one paragraph stand side by side, as before and after. Keep such files out of the repository, in \
    a temporary folder, unless they belong in it.";

/// What an agent at work on a task is told: [`TASK`], and what the project's recipe
/// says of its checks and port, and of a setup that failed.
pub fn task_prompt(recipe: Option<&crate::work::recipe::Recipe>, port: u16, setup: Option<String>, agent: Option<u32>, reviewed: bool) -> String {
    let mut prompt = match agent {
        None => TASK.to_string(),
        Some(n) => HELPER.replace("{n}", &n.to_string()),
    };
    if let Some(checks) = recipe.map(|r| &r.checks).filter(|c| !c.is_empty()) {
        let list = checks.iter().map(|c| format!("`{c}`")).collect::<Vec<_>>().join(", ");
        prompt.push_str(&format!("\n\nThe project decides whether work is right with these commands, run in this \
            folder: {list}. Run them before you say the work is done."));
    }
    if reviewed && agent.is_none() {
        prompt.push_str("\n\nThis project has the changes reviewed before a pull request, which the person starts when you say that \
            the work is done. So do not open one unless you are asked to.");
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

/// What another agent on a task is told in place of [`TASK`].
const HELPER: &str = "You are agent {n} on a task that other agents work on too. You work in a copy of the project \
    that is yours alone, on a branch of your own. Commit as you get things done, the way this project does. Keep \
    the branch's name, do not push it, and open no pull request: when you stop, cowork-deck brings your commits \
    into the task's branch, and the task's first agent sees to the pull request. If your work conflicts with \
    theirs you are told, and asked to settle it in your branch. Do not switch to another branch, and do not make \
    further worktrees. You may do anything inside the copy. What reaches beyond it is put to the person when you \
    try it.";

/// Everything an agent keeps in mind: what one at work on a task is told, from
/// [`task_prompt`], or [`CHAT`] for a chat, and [`FILE_TASK`] and [`SHOW`] for either, and last
/// what it is to know of the tools it has from the deck, and of the memory's if it
/// reaches it.
pub fn instructions(task: Option<String>, tools: &str, memory: bool) -> String {
    let mut told = task.unwrap_or_else(|| CHAT.to_string());
    told.push_str("\n\n");
    told.push_str(FILE_TASK);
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
