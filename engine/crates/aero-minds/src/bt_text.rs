//! Concise text DSL compiler producing validated `aero_nav::BtTree` assets.
//!
//! Grammar examples:
//! - `selector(seq(?sees_target, !chase), seq(?heard_sound, !investigate), !idle)`
//! - `mem_sequence(cooldown(2.0, ?sees_target), action(attack))`
//! - `parallel(2, action(aim), action(strafe))`
//! - `cond(target_dist < 4.0)`

use aero_nav::{BtNode, BtOp, BtTree, BtValue};

const MAX_DEPTH: usize = 32;
const MAX_NODES: usize = 512;

/// Compiled behaviour tree plus action-id -> action-name lookup table.
#[derive(Clone, Debug)]
pub struct CompiledBt {
    pub tree: BtTree,
    pub actions: Vec<String>,
}

struct Parser<'a> {
    src: &'a [u8],
    pos: usize,
    nodes: Vec<BtNode>,
    actions: Vec<String>,
}

/// Parses short readable text into a validated `CompiledBt`.
pub fn parse_bt_text(text: &str) -> Result<CompiledBt, String> {
    let mut p = Parser {
        src: text.as_bytes(),
        pos: 0,
        nodes: Vec::new(),
        actions: Vec::new(),
    };
    p.skip_ws();
    if p.pos >= p.src.len() {
        return Err("behaviour tree text is empty".into());
    }
    let root = p.parse_node(0)?;
    p.skip_ws();
    if p.pos < p.src.len() {
        return Err(format!("unexpected trailing input at byte {}", p.pos));
    }
    let tree = BtTree::new(root, p.nodes).map_err(|e| e.to_string())?;
    Ok(CompiledBt { tree, actions: p.actions })
}

impl<'a> Parser<'a> {
    fn skip_ws(&mut self) {
        while self.pos < self.src.len() {
            let c = self.src[self.pos];
            if c.is_ascii_whitespace() {
                self.pos += 1;
            } else if c == b'#' {
                while self.pos < self.src.len() && self.src[self.pos] != b'\n' {
                    self.pos += 1;
                }
            } else if c == b'/' && self.pos + 1 < self.src.len() && self.src[self.pos + 1] == b'/' {
                self.pos += 2;
                while self.pos < self.src.len() && self.src[self.pos] != b'\n' {
                    self.pos += 1;
                }
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.src.get(self.pos).copied()
    }

    fn expect(&mut self, ch: u8) -> Result<(), String> {
        self.skip_ws();
        if self.peek() == Some(ch) {
            self.pos += 1;
            Ok(())
        } else {
            Err(format!("expected '{}' at byte {}", ch as char, self.pos))
        }
    }

    fn read_ident(&mut self) -> String {
        self.skip_ws();
        let start = self.pos;
        while self.pos < self.src.len() {
            let c = self.src[self.pos];
            if c.is_ascii_alphanumeric() || c == b'_' || c == b'-' || c == b'.' {
                self.pos += 1;
            } else {
                break;
            }
        }
        String::from_utf8_lossy(&self.src[start..self.pos]).into_owned()
    }

    fn read_number(&mut self) -> Result<String, String> {
        self.skip_ws();
        let start = self.pos;
        if self.peek() == Some(b'-') || self.peek() == Some(b'+') {
            self.pos += 1;
        }
        while self.pos < self.src.len() {
            let c = self.src[self.pos];
            if c.is_ascii_digit() || c == b'.' {
                self.pos += 1;
            } else {
                break;
            }
        }
        if self.pos == start {
            return Err(format!("expected number at byte {}", self.pos));
        }
        Ok(String::from_utf8_lossy(&self.src[start..self.pos]).into_owned())
    }

    fn push_node(&mut self, node: BtNode) -> Result<usize, String> {
        if self.nodes.len() >= MAX_NODES {
            return Err("behaviour tree exceeds node limit".into());
        }
        let id = self.nodes.len();
        self.nodes.push(node);
        Ok(id)
    }

    fn intern_action(&mut self, name: String) -> u32 {
        if let Some(i) = self.actions.iter().position(|n| n == &name) {
            i as u32
        } else {
            let i = self.actions.len() as u32;
            self.actions.push(name);
            i
        }
    }

    fn parse_children(&mut self, depth: usize) -> Result<Vec<usize>, String> {
        self.expect(b'(')?;
        let mut kids = Vec::new();
        loop {
            self.skip_ws();
            if self.peek() == Some(b')') {
                self.pos += 1;
                break;
            }
            kids.push(self.parse_node(depth + 1)?);
            self.skip_ws();
            match self.peek() {
                Some(b',') | Some(b';') => { self.pos += 1; }
                Some(b')') => { self.pos += 1; break; }
                _ => return Err(format!("expected ',' or ')' at byte {}", self.pos)),
            }
        }
        if kids.is_empty() {
            return Err("composite node needs at least one child".into());
        }
        Ok(kids)
    }

    fn parse_cond_inner(&mut self) -> Result<BtNode, String> {
        let key = self.read_ident();
        if key.is_empty() {
            return Err(format!("expected condition key at byte {}", self.pos));
        }
        self.skip_ws();
        let op = match self.peek() {
            Some(b'=') => {
                self.pos += 1;
                if self.peek() == Some(b'=') { self.pos += 1; }
                Some(BtOp::Eq)
            }
            Some(b'!') => {
                self.pos += 1;
                if self.peek() == Some(b'=') {
                    self.pos += 1;
                    Some(BtOp::Ne)
                } else {
                    return Err(format!("expected '!=' at byte {}", self.pos));
                }
            }
            Some(b'>') => {
                self.pos += 1;
                if self.peek() == Some(b'=') { self.pos += 1; Some(BtOp::Ge) } else { Some(BtOp::Gt) }
            }
            Some(b'<') => {
                self.pos += 1;
                if self.peek() == Some(b'=') { self.pos += 1; Some(BtOp::Le) } else { Some(BtOp::Lt) }
            }
            _ => None,
        };
        let (op, value) = if let Some(op) = op {
            let raw = self.read_ident();
            let val = if raw == "true" {
                BtValue::Bool(true)
            } else if raw == "false" {
                BtValue::Bool(false)
            } else if raw.contains('.') {
                let f = raw.parse::<f32>().map_err(|_| format!("bad float '{raw}'"))?;
                if !f.is_finite() { return Err("non-finite condition float".into()); }
                BtValue::Float(f)
            } else if let Ok(i) = raw.parse::<i32>() {
                BtValue::Int(i)
            } else {
                let f = raw.parse::<f32>().map_err(|_| format!("bad condition value '{raw}'"))?;
                if !f.is_finite() { return Err("non-finite condition float".into()); }
                BtValue::Float(f)
            };
            (op, val)
        } else {
            (BtOp::Eq, BtValue::Bool(true))
        };
        Ok(BtNode::Condition { key, op, value })
    }

    fn parse_node(&mut self, depth: usize) -> Result<usize, String> {
        if depth > MAX_DEPTH {
            return Err("behaviour tree nesting too deep".into());
        }
        self.skip_ws();
        match self.peek() {
            Some(b'?') => {
                self.pos += 1;
                let node = self.parse_cond_inner()?;
                return self.push_node(node);
            }
            Some(b'!') => {
                self.pos += 1;
                let name = self.read_ident();
                if name.is_empty() { return Err("expected action name after '!'".into()); }
                let id = self.intern_action(name);
                return self.push_node(BtNode::Action(id));
            }
            _ => {}
        }
        let kw = self.read_ident();
        if kw.is_empty() {
            return Err(format!("expected node keyword at byte {}", self.pos));
        }
        match kw.as_str() {
            "sequence" | "seq" => {
                let c = self.parse_children(depth)?;
                self.push_node(BtNode::Sequence(c))
            }
            "selector" | "sel" => {
                let c = self.parse_children(depth)?;
                self.push_node(BtNode::Selector(c))
            }
            "mem_sequence" | "mseq" => {
                let c = self.parse_children(depth)?;
                self.push_node(BtNode::MemSequence(c))
            }
            "mem_selector" | "msel" => {
                let c = self.parse_children(depth)?;
                self.push_node(BtNode::MemSelector(c))
            }
            "parallel" | "par" => {
                self.expect(b'(')?;
                let req_s = self.read_number()?;
                let req = req_s.parse::<usize>().map_err(|_| "invalid parallel count".to_string())?;
                self.expect(b',')?;
                let mut kids = Vec::new();
                loop {
                    kids.push(self.parse_node(depth + 1)?);
                    self.skip_ws();
                    match self.peek() {
                        Some(b',') | Some(b';') => { self.pos += 1; }
                        Some(b')') => { self.pos += 1; break; }
                        _ => return Err("expected ',' or ')' in parallel".into()),
                    }
                }
                self.push_node(BtNode::Parallel { children: kids, required: req })
            }
            "invert" | "not" => {
                self.expect(b'(')?;
                let c = self.parse_node(depth + 1)?;
                self.expect(b')')?;
                self.push_node(BtNode::Inverter(c))
            }
            "until_ok" => {
                self.expect(b'(')?;
                let c = self.parse_node(depth + 1)?;
                self.expect(b')')?;
                self.push_node(BtNode::UntilSuccess(c))
            }
            "until_fail" => {
                self.expect(b'(')?;
                let c = self.parse_node(depth + 1)?;
                self.expect(b')')?;
                self.push_node(BtNode::UntilFail(c))
            }
            "repeat" => {
                self.expect(b'(')?;
                let cnt_s = self.read_number()?;
                let count = cnt_s.parse::<u32>().map_err(|_| "invalid repeat count".to_string())?;
                self.expect(b',')?;
                let c = self.parse_node(depth + 1)?;
                self.expect(b')')?;
                self.push_node(BtNode::Repeater { child: c, count })
            }
            "cooldown" => {
                self.expect(b'(')?;
                let d_s = self.read_number()?;
                let duration = d_s.parse::<f32>().map_err(|_| "invalid cooldown".to_string())?;
                if !duration.is_finite() || duration < 0.0 {
                    return Err("cooldown duration must be finite and >= 0".into());
                }
                self.expect(b',')?;
                let c = self.parse_node(depth + 1)?;
                self.expect(b')')?;
                self.push_node(BtNode::Cooldown { child: c, duration })
            }
            "cond" => {
                self.expect(b'(')?;
                let node = self.parse_cond_inner()?;
                self.expect(b')')?;
                self.push_node(node)
            }
            "action" => {
                self.expect(b'(')?;
                let name = self.read_ident();
                if name.is_empty() { return Err("action name cannot be empty".into()); }
                self.expect(b')')?;
                let id = self.intern_action(name);
                self.push_node(BtNode::Action(id))
            }
            _ => {
                let id = self.intern_action(kw);
                self.push_node(BtNode::Action(id))
            }
        }
    }
}
