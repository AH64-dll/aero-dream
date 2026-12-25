//! Takes calls, runs their commands one after another, and keeps what each agent did.
use crate::edit::Undo;
use crate::words::{commands, words};
use crate::{diff, edit, help, read, Engine, Result};
use aero_world::World;
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Role {
    /// Sees and changes everything.
    Builder,
    /// Knows only what a person at the screen would know.
    Player,
}

pub enum Reply {
    Now(Result<String>),
    /// The engine will give the reply with this number to `Desk::answer`, some ticks later.
    Later(u64),
}

/// What one agent sent, until all of it is done.
pub struct Call {
    /// Chosen by the server, to send the reply back.
    pub id: u64,
    pub who: String,
    pub role: Role,
    left: Vec<String>,
    out: Vec<String>,
    waiting: Option<u64>,
}

#[derive(Default)]
pub(crate) struct Agent {
    pub undo: Vec<Undo>,
    /// What didn't fit in the last reply.
    pub rest: String,
    /// The world at this agent's last `changes`.
    pub known: Option<World>,
    pub claims: Vec<String>,
}

#[derive(Default)]
pub struct Desk {
    calls: Vec<Call>,
    pub(crate) agents: BTreeMap<String, Agent>,
}

/// Letters in a reply before `more` is needed: roughly 400 tokens.
const PAGE: usize = 1400;
const MOST_COMMANDS: usize = 200;

impl Desk {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn take(&mut self, id: u64, who: &str, role: Role, text: &str) {
        let who = match role {
            Role::Player => format!("player\0{who}"),
            Role::Builder => who.into(),
        };
        let mut left = commands(text);
        let mut out = Vec::new();
        if left.len() > MOST_COMMANDS {
            out.push(format!("only the first {MOST_COMMANDS} commands run"));
            left.truncate(MOST_COMMANDS);
        }
        if left.is_empty() {
            left.push("help".into());
        }
        left.reverse();
        self.calls.push(Call { id, who, role, left, out, waiting: None });
    }

    /// Startup has no event loop to finish asynchronous commands or fetch more pages.
    pub fn startup(&mut self, engine: &mut dyn Engine) -> Result<String> {
        let mut call = self.calls.pop().ok_or("missing startup commands")?;
        if !call.out.is_empty() {
            return Err(format!("startup exceeds {MOST_COMMANDS} commands"));
        }
        while let Some(command) = call.left.pop() {
            match self.run(engine, &call.who, call.role, &command) {
                Reply::Now(result) => call.out.push(result.map_err(|e| format!("{command}: {e}"))?),
                Reply::Later(_) => return Err(format!("needs a running game: {command}")),
            }
        }
        Ok(call.out.join("\n"))
    }

    /// The reply that a `Reply::Later` promised.
    pub fn answer(&mut self, number: u64, reply: Result<String>) {
        for call in &mut self.calls {
            if call.waiting == Some(number) {
                call.waiting = None;
                note(call, reply);
                return;
            }
        }
    }

    /// Runs what can run now. Gives finished calls with their replies.
    pub fn work(&mut self, engine: &mut dyn Engine) -> Vec<(u64, String)> {
        let mut done = Vec::new();
        let mut calls = std::mem::take(&mut self.calls);
        for call in &mut calls {
            while call.waiting.is_none() {
                let Some(command) = call.left.pop() else { break };
                match self.run(engine, &call.who, call.role, &command) {
                    Reply::Now(reply) => note(call, reply),
                    Reply::Later(number) => call.waiting = Some(number),
                }
            }
        }
        calls.retain(|call| {
            let finished = call.waiting.is_none() && call.left.is_empty();
            if finished {
                done.push((call.id, self.page(&call.who, call.out.join("\n"))));
            }
            !finished
        });
        calls.append(&mut self.calls);
        self.calls = calls;
        done
    }

    /// Cuts a long reply at a line, and keeps the rest for `more`.
    fn page(&mut self, who: &str, text: String) -> String {
        let agent = self.agents.entry(who.into()).or_default();
        if text.len() <= PAGE {
            agent.rest.clear();
            return if text.is_empty() { "ok".into() } else { text };
        }
        let mut end = PAGE;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        let end = text[..end].rfind('\n').filter(|n| *n > PAGE / 2).unwrap_or(end);
        agent.rest = text[end..].trim_start_matches('\n').to_string();
        format!("{}\n+{} more lines: more", &text[..end], agent.rest.lines().count())
    }

    fn run(&mut self, engine: &mut dyn Engine, who: &str, role: Role, command: &str) -> Reply {
        let mut args = words(command);
        if args.is_empty() {
            return Reply::Now(Ok(String::new()));
        }
        let verb = args.remove(0);
        let verb = verb.as_str();
        if role == Role::Player && !matches!(verb, "help" | "more") {
            if verb == "shot" && args.iter().any(|a| a != "names" && a.parse::<u32>().is_err()) {
                return Reply::Now(Err("player view only: shot [WIDTH] [names]".into()));
            }
            let allowed = engine.commands().iter().any(|c| c.0 == verb && c.1);
            if !allowed {
                let all: Vec<&str> = engine.commands().iter().filter(|c| c.1).map(|c| c.0).collect();
                return Reply::Now(Err(format!("a player can't '{verb}'. You have: {}", all.join(" "))));
            }
        }
        let agent = self.agents.entry(who.into()).or_default();
        Reply::Now(match verb {
            "more" => Ok(std::mem::take(&mut agent.rest)),
            "help" => help::help(engine, role, &args),
            "ls" => read::ls(engine.world(), &args),
            "get" => read::get(engine.world(), &args),
            "find" => read::find(engine.world(), &args),
            "near" => read::near(engine.world(), &args),
            "changes" => diff::changes(engine.world(), &mut agent.known, &args),
            "try" => diff::attempt(engine, &args),
            "claim" | "unclaim" => edit::claim(self, who, verb == "claim", &args),
            "set" | "add" | "del" | "copy" | "rename" | "undo" => {
                let done = match verb {
                    "undo" => edit::undo(self, engine.world(), who),
                    _ => edit::edit(self, engine.world(), who, verb, &args),
                };
                if done.is_ok() {
                    engine.edited();
                }
                done
            }
            _ => match engine.command(who, verb, &args) {
                Some(reply) => return reply,
                None => {
                    let own = help::VERBS.iter().map(|v| v.0).chain(engine.commands().iter().map(|c| c.0));
                    Err(match aero_world::closest(verb, own) {
                        Some(near) => format!("no command '{verb}', did you mean '{near}'?"),
                        None => format!("no command '{verb}'. Try: help"),
                    })
                }
            },
        })
    }
}

/// After a mistake the rest doesn't run, since it was probably meant to build on it.
fn note(call: &mut Call, reply: Result<String>) {
    match reply {
        Ok(text) if text.is_empty() => {}
        Ok(text) => call.out.push(text),
        Err(why) => {
            call.out.push(format!("ERROR {why}"));
            if !call.left.is_empty() {
                call.out.push(format!("not run: {}", call.left.len()));
                call.left.clear();
            }
        }
    }
}
