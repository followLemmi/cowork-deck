//! The agent's process: started, fed, listened to and ended.

use super::model::{Activity, Body};
use super::{claude, lock, Conversation};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::Stdio;
use std::sync::{mpsc, Arc};
use std::time::Duration;

/// The request that has to be answered before anything is asked of it.
pub const FIRST: &str = "first";

/// How much of what it said on stderr is kept, from the end.
const COMPLAINT: usize = 2000;

pub struct Child {
    pub number: u64,
    /// `None` while it is being started.
    pub pid: Option<i32>,
    /// What it is to be told once it is ready.
    pub first: Option<Value>,
    to: mpsc::Sender<Value>,
}

impl Child {
    /// And what it is to read, which is kept for it until it runs.
    pub fn new(number: u64, first: Value) -> (Child, mpsc::Receiver<Value>) {
        let (to, input) = mpsc::channel();
        (Child { number, pid: None, first: Some(first), to }, input)
    }

    pub fn tell(&self, message: Value) {
        // It is gone, and `Conversation::ended` is on its way.
        let _ = self.to.send(message);
    }
}

pub struct Launch {
    pub number: u64,
    pub workspace_id: Option<String>,
    pub cwd: String,
    pub resume: Option<String>,
    pub task: Option<String>,
    /// The copy of the task it works in, and which of its agents it is.
    pub copy: String,
    pub agent: Option<u32>,
}

impl Conversation {
    /// Start a process and stay with it to its end. Blocks.
    pub(super) fn run(self: Arc<Self>, launch: Launch, input: mpsc::Receiver<Value>) {
        let number = launch.number;
        let why = self.spawn(launch, input).unwrap_or_else(|why| why);
        self.ended(number, why);
    }

    /// Say that the copy is being made, or not any more. Not for one that is there.
    fn copying(&self, launch: &Launch, begins: bool) {
        if begins && Path::new(&launch.cwd).is_dir() {
            return;
        }
        self.with(|st| {
            if st.child.as_ref().is_some_and(|c| c.number == launch.number) {
                st.activity = Some(if begins { Activity::Copying } else { Activity::Starting });
            }
        });
    }

    /// How it ended, or why it did not start.
    fn spawn(self: &Arc<Self>, launch: Launch, input: mpsc::Receiver<Value>) -> Result<String, String> {
        let core = &self.shared.core;
        let ws = launch.workspace_id.as_deref();
        let (program, mut env) = core.agent_command(ws);
        let mut task = None;
        if let Some(id) = &launch.task {
            self.copying(&launch, true);
            let recipe = ws.and_then(|ws| self.shared.recipes.get(ws));
            let taken = self.shared.tasks.take_up(id, &env, recipe.as_ref(), &launch.copy)?;
            if let Some(text) = taken.note {
                self.with(|st| self.log(st).push(None, Body::Note { text }));
                (self.shared.listed)();
            }
            self.copying(&launch, false);
            env = crate::work::with_port(&env, taken.port);
            task = Some(claude::task_prompt(recipe.as_ref(), taken.port, taken.agent, launch.agent));
        }
        if !Path::new(&launch.cwd).is_dir() {
            return Err(format!("There is no folder {}.", launch.cwd));
        }
        #[cfg(test)]
        let program = self.shared.program.clone().or(program);
        let program = program.ok_or("Claude Code was not found on this machine.")?;
        let session = self.session();
        let args = claude::args(task, crate::memory::session_args(ws), recall(core, &session, ws), launch.resume.as_deref());

        // In the agents' slice, where there is one. Not in a test, which runs its own.
        let sliced = cfg!(not(test)) && super::machine::ceiling();
        let mut command = super::machine::command(&program, sliced);
        command.args(args).envs(env).current_dir(&launch.cwd);
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        for name in claude::inherited(std::env::vars_os().filter_map(|(k, _)| k.into_string().ok())) {
            command.env_remove(name);
        }
        // A process session of its own, so that whatever it starts can be found and
        // ended with it.
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            // Safety: `setsid` and `setpriority` are safe to call between fork and exec.
            // Lower in line for the processor than the person's own, here and in all it
            // starts. Not being able to is no reason not to start.
            unsafe {
                command.pre_exec(|| {
                    if libc::setsid() < 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    libc::setpriority(libc::PRIO_PROCESS, 0, super::machine::NICE);
                    Ok(())
                });
            }
        }
        let mut child = command.spawn().map_err(|e| format!("Claude Code could not be started: {e}"))?;
        let pid = child.id() as i32;
        let (mut stdin, stdout, mut stderr) = (
            child.stdin.take().expect("it is a pipe"),
            child.stdout.take().expect("it is a pipe"),
            child.stderr.take().expect("it is a pipe"),
        );

        // Given up on in the meantime. Its input is dropped with this.
        let wanted = {
            let mut st = lock(&self.state);
            let current = st.child.as_mut().filter(|c| c.number == launch.number);
            current.map(|c| c.pid = Some(pid)).is_some()
        };
        if !wanted {
            end(vec![pid]);
            let _ = child.wait();
            return Err(String::new());
        }

        std::thread::spawn(move || {
            // Until it stops reading, or nobody has anything to say to it any more,
            // which closes its input.
            for message in input {
                let mut line = message.to_string();
                line.push('\n');
                if stdin.write_all(line.as_bytes()).and_then(|()| stdin.flush()).is_err() {
                    return;
                }
            }
        });
        let complaint = std::thread::spawn(move || {
            let (mut tail, mut some) = (Vec::new(), [0; 1024]);
            while let Ok(n @ 1..) = stderr.read(&mut some) {
                tail.extend_from_slice(&some[..n]);
                tail.drain(..tail.len().saturating_sub(COMPLAINT));
            }
            String::from_utf8_lossy(&tail).trim().to_string()
        });
        let (heard_all, all_heard) = mpsc::channel::<()>();
        let this = self.clone();
        std::thread::spawn(move || {
            let mut lines = BufReader::new(stdout).split(b'\n');
            while let Some(Ok(line)) = lines.next() {
                this.hear(launch.number, &line);
            }
            drop(heard_all);
        });

        let status = child.wait().map_err(|e| e.to_string())?;
        // What it printed last is worth waiting for, but not what a process it left
        // behind may still print.
        let _ = all_heard.recv_timeout(Duration::from_secs(2));
        end(vec![pid]);
        let complaint = complaint.join().unwrap_or_default();
        Ok(if complaint.is_empty() { format!("Claude Code ended unexpectedly ({status}).") } else { complaint })
    }
}

/// The hook that adds what memory has on a message to it. See
/// [`crate::hooks::build_settings_json`].
fn recall(core: &crate::core::Core, session: &str, workspace: Option<&str>) -> Option<String> {
    if core.listener_port == 0 {
        return None;
    }
    let command = crate::hooks::memory_command(&core.reporter_path, core.listener_port, session, workspace);
    Some(json!({ "hooks": { "UserPromptSubmit": [{ "hooks": [{ "type": "command", "command": command }] }] } }).to_string())
}

/// End these and whatever they started. Waits for that, for two seconds or so.
pub fn end(pids: Vec<i32>) {
    crate::pty::end_process_sessions(&pids);
}
