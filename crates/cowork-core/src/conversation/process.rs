//! The agent's process: started, fed, listened to and ended.

use super::model::{Activity, Body};
use super::door::Door;
use super::runtime::{Opened, Said, Start};
use super::{instructions, lock, Conversation};
use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::Stdio;
use std::sync::{mpsc, Arc};
use std::time::Duration;

/// The request that has to be answered before anything is asked of it.
pub const FIRST: &str = "first";

/// The one to go on with another model.
pub const CHOSEN: &str = "model";

/// How much of what it said on stderr is kept, from the end.
const COMPLAINT: usize = 2000;

/// What a person said, under the name it is sent by.
#[derive(Debug, Clone)]
pub struct Message {
    pub name: String,
    pub text: String,
}

impl Message {
    pub fn said(&self) -> Said<'_> {
        Said::Message { name: &self.name, text: &self.text }
    }
}

pub struct Child {
    pub number: u64,
    /// `None` while it is being started.
    pub pid: Option<i32>,
    /// What it is to be told once it is ready.
    pub first: Option<Message>,
    to: mpsc::Sender<Value>,
}

impl Child {
    /// And what it is to read, which is kept for it until it runs.
    pub fn new(number: u64, first: Message) -> (Child, mpsc::Receiver<Value>) {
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
    pub profile: Option<String>,
    /// It is a session with a pool.
    pub pool: bool,
    pub role: Option<crate::work::roles::Role>,
    /// The model a person chose for it.
    pub chosen: Option<String>,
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
        let runtime = self.runtime.clone();
        let (program, mut env) = self.shared.agent(ws, &*runtime);
        let profile = self.shared.profile(ws, runtime.id(), launch.profile.as_deref())?;
        if let Some(profile) = &profile {
            env.extend(self.shared.profiled(profile, &*runtime)?);
        }
        let mut task = None;
        if let Some(id) = &launch.task {
            self.copying(&launch, true);
            let recipe = ws.and_then(|ws| self.shared.recipes.get(ws));
            let secrets = |folder: &Path| ws.map_or_else(|| Ok(Vec::new()), |ws| self.shared.secrets.values(ws, folder));
            let taken = self.shared.tasks.take_up(id, &env, recipe.as_ref().map(|r| (r, &secrets as &crate::work::secrets::Read)))?;
            if let Some(text) = taken.note {
                self.with(|st| self.log(st).push(None, Body::Note { text }));
                (self.shared.listed)();
            }
            self.copying(&launch, false);
            env = crate::work::with_port(&env, taken.port);
            task = Some(instructions::task_prompt(recipe.as_ref(), taken.port, taken.agent));
        }
        if launch.pool {
            task = Some(super::pool::SESSION.to_string());
        }
        if !Path::new(&launch.cwd).is_dir() {
            return Err(format!("There is no folder {}.", launch.cwd));
        }
        #[cfg(test)]
        let program = self.shared.program.clone().or(program);
        let program = program.ok_or_else(|| format!("{} was not found on this machine.", runtime.name()))?;
        let session = self.session();
        // The deck's own tools, where there are any for it. Without the program that
        // carries what they are asked, it does without them.
        let reporter = &core.reporter_path;
        let told = self.told_of_tools().filter(|_| Path::new(reporter).is_file());
        let tools = told.is_some().then(|| Door::open().map(Arc::new)).transpose().map_err(|e| format!("Its tools could not be made ready: {e}."))?;
        let resume = launch.resume.as_deref().filter(|_| runtime.capabilities().resume);
        let memory = runtime.capabilities().memory.then(|| crate::memory::server(ws)).flatten();
        // What memory has on a message goes with it, where the runtime asks a command first.
        let recall = memory.as_ref().filter(|_| core.listener_port != 0)
            .map(|_| crate::hooks::memory_command(reporter, core.listener_port, &session, ws));
        let profile = self.shared.roles.get().apply(launch.role, launch.chosen.as_deref(), runtime.id(), profile);
        let start = Start {
            reporter,
            cwd: &launch.cwd,
            task: launch.task.is_some() || launch.pool,
            resume,
            instructions: instructions::instructions(task, told.as_deref().unwrap_or_default(), memory.is_some()),
            tools: tools.as_ref().map(|t| t.tools(reporter)),
            memory,
            recall,
            profile: profile.as_ref(),
        };
        let Opened { args, mut link, door } = runtime.open(&start)?;
        let door: Option<Arc<Door>> = door.map(Arc::new);

        // In the agents' slice, where there is one. Not in a test, which runs its own.
        let sliced = cfg!(not(test)) && super::machine::ceiling();
        let mut command = super::machine::command(&program, sliced);
        command.args(args).envs(env).env(crate::procs::SESSION, &session).current_dir(&launch.cwd);
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        for name in runtime.unset(&mut std::env::vars_os().filter_map(|(k, _)| k.into_string().ok())) {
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
        let mut child = command.spawn().map_err(|e| format!("{} could not be started: {e}", runtime.name()))?;
        let pid = child.id() as i32;
        let (mut stdin, stdout, mut stderr) = (
            child.stdin.take().expect("it is a pipe"),
            child.stdout.take().expect("it is a pipe"),
            child.stderr.take().expect("it is a pipe"),
        );

        // Given up on in the meantime. Its input is dropped with this.
        let wanted = {
            let mut st = lock(&self.state);
            match st.child.as_mut().filter(|c| c.number == launch.number) {
                Some(child) => {
                    child.pid = Some(pid);
                    link.say(Said::Start { id: FIRST }).into_iter().for_each(|m| child.tell(m));
                    st.link = Some(link);
                    true
                }
                None => false,
            }
        };
        if !wanted {
            end(vec![pid]);
            let _ = child.wait();
            return Err(String::new());
        }

        if let Some(door) = &door {
            let (this, number) = (self.clone(), launch.number);
            door.listen(move |asked| this.heard(number, &asked)).map_err(|e| format!("{} could not be listened to: {e}", runtime.name()))?;
        }
        if let Some(tools) = &tools {
            // Not held by who listens, or it would never close.
            let (this, number, door) = (self.clone(), launch.number, Arc::downgrade(tools));
            let answer = move |asked: Value| {
                let answer = this.serve(number, &asked["asked"]);
                if let Some(door) = door.upgrade() {
                    door.take(&serde_json::json!({ "door": asked["door"], "answer": answer }));
                }
            };
            tools.listen(answer).map_err(|e| format!("The tools for sessions could not be made ready: {e}."))?;
        }
        std::thread::spawn(move || {
            // Until it stops reading, or nobody has anything to say to it any more,
            // which closes its input.
            for message in input {
                if door.as_ref().is_some_and(|d| d.take(&message)) {
                    continue;
                }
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
        Ok(if complaint.is_empty() { format!("{} ended unexpectedly ({status}).", runtime.name()) } else { complaint })
    }
}

/// End these and whatever they started. Waits for that, for two seconds or so.
pub fn end(pids: Vec<i32>) {
    crate::pty::end_process_sessions(&pids);
}
