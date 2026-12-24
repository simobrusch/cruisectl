//! What the agent wanted to do and wasn't allowed to.

use serde_json::Value;

use crate::agent::words::name;

/// More would help nobody.
const MOST: usize = 50;
/// Which field of a tool's input says best what it was about.
const TARGETS: [&str; 4] = ["command", "file_path", "path", "pattern"];

#[derive(Default)]
pub(super) struct Refused {
    /// As they happened, only with the names of the tools.
    names: Vec<String>,
    /// From the results, which are complete.
    calls: Vec<String>,
}

impl Refused {
    pub fn add_name(&mut self, tool: &Value) {
        add(&mut self.names, tool, None);
    }

    pub fn add_calls(&mut self, denials: &Value) {
        for denial in denials.as_array().into_iter().flatten() {
            let input = &denial["tool_input"];
            let target = TARGETS.iter().find_map(|field| input[field].as_str());
            add(&mut self.calls, &denial["tool_name"], target);
        }
    }

    pub fn list(&self) -> Vec<String> {
        let list = if self.calls.is_empty() {
            &self.names
        } else {
            &self.calls
        };
        list.clone()
    }
}

fn add(list: &mut Vec<String>, tool: &Value, target: Option<&str>) {
    if list.len() >= MOST {
        return;
    }
    let tool = name(tool.as_str().unwrap_or("?"));
    let entry = match target {
        Some(target) => format!("{tool}: {}", name(target)),
        None => tool,
    };
    if !list.contains(&entry) {
        list.push(entry);
    }
}
