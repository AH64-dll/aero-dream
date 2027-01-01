//! Takes calls, runs their commands one after another, and keeps what each agent did.
use crate::edit::Undo;
use crate::habits::{our_command, with_hint};
use crate::words::{commands, words};
use crate::{diff, edit, help, read, Engine, Expectation, Result};
use aero_world::World;
use std::time::{Duration, Instant};
use std::collections::BTreeMap;

/// Whether the person themselves says it, from a shell without a name or from the editor, and not an agent.
pub fn is_person(who: &str) -> bool {
    matches!(who, "shell" | "user" | "editor" | "list")
}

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
    /// An ordinary edit that does the same. It runs in the name of this agent, so `undo`, `keep` and claims know it.
    Edit(String),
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
    has_edited: bool,
    structured: bool,
}

#[derive(Default)]
pub(crate) struct Agent {
    pub undo: Vec<Undo>,
    /// What didn't fit in the last reply.
    pub rest: String,
    /// The world at this agent's last `changes`.
    pub known: Option<World>,
    pub claims: Vec<String>,
    /// Its last command.
    last: Option<Instant>,
}

#[derive(Default)]
pub struct Desk {
    calls: Vec<Call>,
    pub(crate) agents: BTreeMap<String, Agent>,
    /// Edits since the last `keep`, with who made them.
    edits: Vec<(String, String)>,
}

/// Letters in a reply before `more` is needed: roughly 400 tokens.
const PAGE: usize = 1400;
const MOST_COMMANDS: usize = 1000;
/// Whoever said something within this time is still at work in the game.
const AT_WORK: Duration = Duration::from_secs(120);
/// What takes the world away from everybody.
const ENDS: [&str; 4] = ["quit", "restart", "load", "replay"];

impl Desk {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether somebody changed what no `keep` has written down.
    pub fn has_edits(&self) -> bool {
        !self.edits.is_empty()
    }

    /// One agent doesn't end the game, or begin it again, under the hands of another.
    /// A shell that gave no name is most often the same agent, so it holds nobody back.
    fn leaves_others(&self, who: &str, verb: &str) -> Result<()> {
        if is_person(who) || !ENDS.contains(&verb) {
            return Ok(());
        }
        let quiet = |a: &Agent| a.last.map(|t| t.elapsed()).filter(|t| *t < AT_WORK);
        let others = self.agents.iter().filter(|a| a.0 != who && !matches!(a.0.as_str(), "list" | "shell")).filter_map(|(name, a)| Some((name, quiet(a)?)));
        let Some((name, ago)) = others.min_by_key(|o| o.1) else { return Ok(()) };
        let name = name.rsplit('\0').next().unwrap_or_default();
        let way = if verb == "quit" {
            "Leave it running: it rests by itself and costs next to nothing. For a newer engine, or to break things: open own"
        } else {
            "For a copy only for you, in which that works: open own"
        };
        let word = if verb == "quit" { "close" } else { verb };
        Err(format!("{name} works in this game too, {} s ago. {way}. If that is you as well: {word} anyway", ago.as_secs()))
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
        let structured = left.len() == 1 && left.first().is_some_and(|cmd| {
            let v = words(cmd);
            v.first().is_some_and(|s|s=="schema" || s=="shot" && v.iter().any(|t|t=="json=true"))
        });
        self.calls.push(Call { id, who, role, left, out, waiting: None, has_edited: false, structured });
    }

    /// Runs a whole file of commands at once, before the game begins, when nothing can finish later or be read page by page.
    /// Things may be named before the line that adds them.
    pub fn startup(&mut self, engine: &mut dyn Engine, text: &str) -> Result<()> {
        let mut left = commands(text);
        loop {
            let (count, mut early) = (left.len(), Vec::new());
            let mut whys = Vec::new();
            for command in left {
                match self.run(engine, "start", Role::Builder, &command) {
                    Reply::Now(Ok(_)) => {}
                    Reply::Now(Err(why)) => {
                        let missing = why.split("no entity '").nth(1).and_then(|w| w.split('\'').next()).map(String::from);
                        let why = format!("{command}: {why}");
                        let Some(missing) = missing else { return Err(why) };
                        whys.push((missing, why));
                        early.push(command);
                    }
                    Reply::Later(_) | Reply::Edit(_) => return Err(format!("needs a running game: {command}")),
                }
            }
            if early.is_empty() {
                return Ok(());
            }
            if early.len() == count {
                // The one to blame waits for a thing that no other line adds.
                let is_added = |name: &str| early.iter().any(|c| c.split_whitespace().nth(1) == Some(name));
                let at = whys.iter().position(|(missing, _)| !is_added(missing)).unwrap_or(0);
                return Err(whys.swap_remove(at).1);
            }
            left = early;
        }
    }

    /// Whether somebody waits for an answer.
    pub fn is_waiting(&self) -> bool {
        !self.calls.is_empty()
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
                call.has_edited |= matches!(command.as_str(), "errors" | "log") || is_edit(command.split_whitespace().next().unwrap_or(""));
                match self.run(engine, &call.who, call.role, &command) {
                    Reply::Now(reply) => note(call, reply),
                    Reply::Later(number) => call.waiting = Some(number),
                    Reply::Edit(_) => {}
                }
            }
        }
        calls.retain_mut(|call| {
            let finished = call.waiting.is_none() && call.left.is_empty();
            if finished {
                if call.has_edited {
                    call.out.extend(engine.troubles().into_iter().take(8).map(|t| format!("BUT {t}")));
                }
                let text = call.out.join("\n");
                done.push((call.id, if call.structured { text } else { self.page(&call.who, counted(&text)) }));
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
        let line = text[..end].rfind('\n').map_or(0, |n| n + 1);
        let whole = line + text[line..].find('\n').unwrap_or(text.len() - line);
        // Half of a JSON object is of no use to anybody, so those come whole unless they are huge.
        let end = if text[line..].starts_with('{') && whole - line <= PAGE * 40 {
            whole
        } else {
            text[..end].rfind('\n').filter(|n| *n > PAGE / 2).unwrap_or(end)
        };
        if text[end..].trim().is_empty() {
            agent.rest.clear();
            return text;
        }
        agent.rest = text[end..].trim_start_matches('\n').to_string();
        format!("{}\n+{} more lines: more", &text[..end], agent.rest.lines().count())
    }

    fn run(&mut self, engine: &mut dyn Engine, who: &str, role: Role, command: &str) -> Reply {
        let mut args = words(command);
        if args.is_empty() {
            return Reply::Now(Ok(String::new()));
        }
        // Whoever comes from another engine types its words first. That costs no round trip here.
        if let Some(own) = other_word(&args[0]).filter(|_| !engine.commands().iter().any(|c| c.0 == args[0])) {
            let rest = &command.trim_start()[args[0].len()..];
            return self.run(engine, who, role, &format!("{own}{rest}"));
        }
        let verb = args.remove(0);
        let verb = verb.as_str();
        if verb == "look" && args.len() > 1 && args[0] == "at" {
            args.remove(0);
        }
        if role == Role::Player && !matches!(verb, "help" | "more") {
            if verb == "look" && !args.is_empty() {
                return Reply::Now(Err("player view only: look".into()));
            }
            if verb == "shot" && args.iter().any(|a| a != "names" && !a.split('x').all(|n| n.parse::<u32>().is_ok())) {
                return Reply::Now(Err("player view only: shot [WIDTH] [names]".into()));
            }
            let allowed = engine.commands().iter().any(|c| c.0 == verb && c.1);
            if !allowed {
                let all: Vec<&str> = engine.commands().iter().filter(|c| c.1).map(|c| c.0).collect();
                return Reply::Now(Err(format!("a player can't '{verb}'. You have: {}", all.join(" "))));
            }
        }
        if let Err(why) = engine.allows(who, verb) {
            return Reply::Now(Err(why));
        }
        let is_sure = ENDS.contains(&verb) && args.last().is_some_and(|a| a == "anyway");
        if is_sure {
            args.pop();
        } else if let Err(why) = self.leaves_others(who, verb) {
            return Reply::Now(Err(why));
        }
        let agent = self.agents.entry(who.into()).or_default();
        agent.last = Some(Instant::now());
        Reply::Now(match verb {
            "more" => Ok(std::mem::take(&mut agent.rest)),
            "help" => help::help(engine, role, &args),
            "ls" => read::ls(engine.world(), &args),
            "get" => read::get(engine.world(), &args).map(|said| {
                // A field alone is often read by a program.
                let whole = args.iter().filter(|a| !a.contains('.')).filter_map(|a| engine.world().find(a).ok()).collect::<Vec<_>>();
                whole.into_iter().flat_map(|e| engine.remarks(e)).fold(said, |said, more| format!("{said}\n{more}"))
            }),
            "find" => read::find(engine.world(), &args),
            "near" => read::near(engine.world(), &args),
            "expect" => match expect(engine.world(), &args) {
                Ok(Some(ticks)) => {
                    // The game tries again after each tick.
                    let conditions = &args[..args.len() - 2];
                    let wait: Vec<String> = [format!("{ticks}t"), "until".into()].iter().chain(conditions).cloned().collect();
                    return engine.command(who, "step", &wait).unwrap_or(Reply::Now(Err("nothing here can wait".into())));
                }
                Ok(None) => Ok("yes".into()),
                Err(why) => Err(why),
            },
            "changes" => diff::changes(engine.world(), &mut agent.known, &args),
            "try" => diff::attempt(engine, &args),
            "keep" | "restart" => {
                let fresh = verb == "restart" && args == ["fresh"];
                let edits = shortened(self.edits.iter().filter(|e| !fresh || e.0 != who));
                let done = engine.start_again(&edits, verb == "keep");
                if done.is_ok() && fresh {
                    self.edits.retain(|e|e.0!=who);
                    agent.undo.clear();
                }
                if done.is_ok() && verb == "keep" {
                    self.edits.clear();
                }
                done
            }
            "claim" | "unclaim" => edit::claim(self, who, verb == "claim", &args),
            "claims" => {
                let lines: Vec<String> = self
                    .agents
                    .iter()
                    .filter(|(_, a)| !a.claims.is_empty())
                    .map(|(name, a)| format!("{name}: {}", a.claims.join(" ")))
                    .collect();
                Ok(if lines.is_empty() { "no claims".into() } else { lines.join("\n") })
            }
            "edits" => Ok(unkept(&self.edits, args.first().map(String::as_str))),
            "undo" if !args.is_empty() => {
                engine.bring(command);
                let done = self.undo_some(engine.world(), who, &args);
                if done.is_ok() {
                    engine.edited();
                }
                done
            }
            _ if our_command(verb, &args).is_some() && !engine.commands().iter().any(|c| c.0 == verb) => {
                return self.run(engine, who, role, &our_command(verb, &args).unwrap_or_default());
            }
            _ if is_edit(verb) => {
                engine.bring(command);
                let done = match verb {
                    "undo" => edit::undo(self, engine.world(), who),
                    _ => edit::edit(self, engine.world(), who, verb, &args),
                };
                if done.is_ok() {
                    engine.edited();
                    if verb != "undo" {
                        self.edits.push((who.into(), command.trim().into()));
                        if self.edits.len() > MOST_EDITS {
                            let all = std::mem::take(&mut self.edits);
                            all.iter().for_each(|e| remember(&mut self.edits, &e.0, &e.1));
                        }
                    } else if let Some(last) = self.edits.iter().rposition(|e| e.0 == who) {
                        self.edits.remove(last);
                    }
                }
                done
            }
            _ => match engine.command(who, verb, &args) {
                // Only edits, so that this can't go round in circles.
                Some(Reply::Edit(same)) if same.starts_with("add ") || same.starts_with("set ") || same.starts_with("del ") => {
                    return self.run(engine, who, role, &same);
                }
                Some(Reply::Edit(same)) => Err(format!("'{verb}' gave no edit: {same}")),
                Some(reply) => return reply,
                None => {
                    let others = engine.commands();
                    let own = help::VERBS.iter().map(|v| v.0).chain(others.iter().map(|c| c.0));
                    let why = match aero_world::closest(verb, own) {
                        Some(near) => format!("no command '{verb}', did you mean '{near}'?"),
                        None => format!("no command '{verb}'. Try: help"),
                    };
                    Err(with_hint(why, verb))
                }
            },
        })
    }
}

/// Nothing if it is true, or how long to wait for it.
fn expect(world: &World, args: &[String]) -> Result<Option<u32>> {
    let (expectation, most) = Expectation::read(args)?;
    match (expectation.differs(world)?, most) {
        (None, _) => Ok(None),
        (Some(_), Some(ticks)) => Ok(Some(ticks)),
        (Some(why), None) => Err(format!("no: {why}")),
    }
}

fn other_word(verb: &str) -> Option<&'static str> {
    Some(match verb {
        "remove" | "delete" | "rm" | "destroy" | "despawn" => "del",
        "spawn" | "create" | "new" => "add",
        "list" => "ls",
        "duplicate" | "clone" => "copy",
        "screenshot" => "shot",
        "assert" => "expect",
        _ => return None,
    })
}

impl Desk {
    /// `undo 5`, `undo all`, `undo of=modeler all`: several at once, also those of somebody who isn't there any more.
    fn undo_some(&mut self, world: &mut World, who: &str, args: &[String]) -> Result<String> {
        let (mut of, mut times) = (who.to_string(), 1);
        for word in args {
            match (word.strip_prefix("of="), word.parse::<usize>()) {
                (Some(name), _) => of = name.into(),
                (_, Ok(n)) if n > 0 => times = n,
                _ if word == "all" => times = usize::MAX,
                _ => return Err("write: undo, undo 5, undo all, or undo of=NAME all".into()),
            }
        }
        let mut done = 0;
        let mut last = String::new();
        // What was kept stays: only as many as are still unkept.
        while done < times {
            let Some(at) = self.edits.iter().rposition(|e| e.0 == of) else { break };
            match edit::undo(self, world, &of) {
                Ok(said) => last = said,
                Err(_) => break,
            }
            self.edits.remove(at);
            done += 1;
        }
        match done {
            0 => Err(format!("{of} has no unkept edits to undo")),
            1 => Ok(last),
            _ => Ok(format!("took back {done} edits of {of}")),
        }
    }
}

/// So many are remembered as they were typed. More are shortened: a slider that is dragged makes thousands.
const MOST_EDITS: usize = 4000;

/// What `keep` writes. Until then all are there, as an `undo` brings back the value before the last.
fn shortened<'a>(edits: impl Iterator<Item = &'a (String, String)>) -> Vec<String> {
    let mut out = Vec::new();
    edits.for_each(|e| remember(&mut out, &e.0, &e.1));
    out.into_iter().map(|e| e.1).collect()
}

/// Who changed what since the last `keep`: how many for each, or those of one.
fn unkept(edits: &[(String, String)], of: Option<&str>) -> String {
    let mut whole: Vec<(String, String)> = Vec::new();
    edits.iter().for_each(|e| remember(&mut whole, &e.0, &e.1));
    if let Some(of) = of {
        let lines: Vec<String> = whole.iter().filter(|e| e.0 == of).map(|e| e.1.chars().take(160).collect()).collect();
        return if lines.is_empty() { format!("{of} has no unkept edits") } else { lines.join("\n") };
    }
    let mut counts: Vec<(&str, usize, &str)> = Vec::new();
    for (who, what) in &whole {
        match counts.iter_mut().find(|c| c.0 == who) {
            Some(c) => (c.1, c.2) = (c.1 + 1, what),
            None => counts.push((who, 1, what)),
        }
    }
    let line = |c: &(&str, usize, &str)| format!("{}: {}, last: {}", c.0, c.1, c.2.chars().take(90).collect::<String>());
    if counts.is_empty() { "all is kept".into() } else { counts.iter().map(line).collect::<Vec<_>>().join("\n") }
}

fn is_edit(verb: &str) -> bool {
    matches!(verb, "set" | "add" | "del" | "copy" | "build" | "wheels" | "rename" | "undo")
}

/// Tuning sets the same number many times. Only the last one counts.
fn remember(edits: &mut Vec<(String, String)>, who: &str, command: &str) {
    let targets = |c: &str| -> Option<Vec<String>> {
        let all = words(c);
        let sets = all.first().is_some_and(|w| w == "set") && all.len() > 1;
        let one = |w: &String| w.split_once('=').map(|(to, _)| to.to_string()).filter(|to| !to.ends_with(['+', '-', '*', '/']));
        if sets { all[1..].iter().map(one).collect() } else { None }
    };
    if let Some(new) = targets(command) {
        // Only right behind each other: something in between may depend on the older value.
        while edits.last().is_some_and(|e| e.0 == who && targets(&e.1).is_some_and(|old| old.iter().all(|t| new.contains(t)))) {
            edits.pop();
        }
    }
    edits.push((who.into(), command.trim().into()));
}

/// The same trouble in many lines is said once, with how often it was there.
fn counted(text: &str) -> String {
    let is_trouble = |l: &str| ["ERROR ", "BUT ", "not shown as asked: "].iter().any(|w| l.starts_with(w));
    let mut times: BTreeMap<&str, usize> = BTreeMap::new();
    text.lines().filter(|l| is_trouble(l)).for_each(|l| *times.entry(l).or_default() += 1);
    if times.values().all(|n| *n < 2) {
        return text.into();
    }
    let mut out = Vec::new();
    for line in text.lines() {
        match times.get(line).copied() {
            None => out.push(line.to_string()),
            Some(0) => {}
            Some(1) => out.push(line.to_string()),
            Some(n) => {
                out.push(format!("{line} ({n} times)"));
                times.insert(line, 0);
            }
        }
    }
    out.join("\n")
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

#[cfg(test)]
mod counting {
    #[test]
    fn the_same_trouble_is_said_once() {
        assert_eq!(super::counted("tick 1\nERROR a\ntick 1\nERROR a\nERROR b"), "tick 1\nERROR a (2 times)\ntick 1\nERROR b");
        assert_eq!(super::counted("a\na"), "a\na");
    }
}
