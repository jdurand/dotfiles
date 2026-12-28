use anyhow::{anyhow, Result};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct TmuxinatorProject {
    pub name: String,
    pub root: String,
    pub windows: Vec<TmuxinatorWindow>,
    pub startup_window: Option<String>,
    pub startup_pane: Option<usize>,
    pub attach: bool,
    pub on_project_start: Option<String>,
    pub on_project_first_start: Option<String>,
}

#[derive(Debug, Clone)]
pub struct TmuxinatorWindow {
    pub name: String,
    pub root: String,
    pub layout: Option<String>,
    pub panes: Vec<TmuxinatorPane>,
    pub pre_window: Option<String>,
}

#[derive(Debug, Clone)]
pub struct TmuxinatorPane {
    pub label: Option<String>,
    pub commands: Vec<String>,
}

impl TmuxinatorProject {
    pub fn load(path: &Path) -> Result<Self> {
        let content = std::fs::read_to_string(path)?;
        if content.contains("<%") {
            return Err(anyhow!("ERB templates are not supported for Rex projects"));
        }
        let value: Value = serde_yml::from_str(&content)?;
        let object = value
            .as_object()
            .ok_or_else(|| anyhow!("tmuxinator project must be a mapping"))?;
        let fallback_name = path
            .file_stem()
            .and_then(|name| name.to_str())
            .unwrap_or("project");
        let name = string(object.get("name"))
            .unwrap_or(fallback_name)
            .to_string();
        let root = expand_home(string(object.get("root")).unwrap_or("~"))?;
        let pre_window = string(object.get("pre_window")).map(str::to_string);
        let windows =
            object
                .get("windows")
                .and_then(Value::as_array)
                .map_or(Ok(Vec::new()), |windows| {
                    windows
                        .iter()
                        .map(|window| parse_window(window, &root, pre_window.clone()))
                        .collect()
                })?;
        if windows.is_empty() {
            return Err(anyhow!("tmuxinator project '{}' has no windows", name));
        }
        Ok(Self {
            name,
            root,
            windows,
            startup_window: string(object.get("startup_window"))
                .map(str::to_string)
                .or_else(|| {
                    object
                        .get("startup_window")
                        .and_then(Value::as_i64)
                        .map(|n| n.to_string())
                }),
            startup_pane: object
                .get("startup_pane")
                .and_then(Value::as_u64)
                .map(|n| n as usize),
            attach: object
                .get("attach")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            on_project_start: string(object.get("on_project_start")).map(str::to_string),
            on_project_first_start: string(object.get("on_project_first_start"))
                .map(str::to_string),
        })
    }

    pub fn summary(&self) -> String {
        format!(
            "Root: {}\nWindows: {}",
            self.root,
            self.windows
                .iter()
                .map(|window| window.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )
    }

    pub fn rex_request(&self) -> Value {
        json!({ "label": self.name, "initial_windows": self.windows.iter().map(TmuxinatorWindow::rex_window).collect::<Vec<_>>() })
    }

    pub fn startup_indices(&self) -> (usize, usize) {
        let window = self
            .startup_window
            .as_ref()
            .and_then(|target| {
                target
                    .parse::<usize>()
                    .ok()
                    .map(|index| if index == 0 { 0 } else { index - 1 })
                    .or_else(|| {
                        self.windows
                            .iter()
                            .position(|window| window.name == *target)
                    })
            })
            .unwrap_or(0)
            .min(self.windows.len() - 1);
        (window, self.startup_pane.unwrap_or(1).saturating_sub(1))
    }
}

impl TmuxinatorWindow {
    fn rex_window(&self) -> Value {
        json!({ "window_label": self.name, "layout": layout_for(&self.panes, self.layout.as_deref(), &self.root, self.pre_window.as_deref()) })
    }
}

fn parse_window(
    value: &Value,
    inherited_root: &str,
    pre_window: Option<String>,
) -> Result<TmuxinatorWindow> {
    let object = value
        .as_object()
        .ok_or_else(|| anyhow!("every window must be a named mapping"))?;
    let (name, definition) = object
        .iter()
        .next()
        .ok_or_else(|| anyhow!("window is empty"))?;
    let default = TmuxinatorPane {
        label: None,
        commands: Vec::new(),
    };
    match definition {
        Value::Object(options) => {
            let root = expand_home(string(options.get("root")).unwrap_or(inherited_root))?;
            let panes = options
                .get("panes")
                .and_then(Value::as_array)
                .map_or(Ok(vec![default]), |panes| {
                    panes.iter().map(parse_pane).collect()
                })?;
            Ok(TmuxinatorWindow {
                name: name.clone(),
                root,
                layout: string(options.get("layout")).map(str::to_string),
                panes,
                pre_window,
            })
        }
        _ => Ok(TmuxinatorWindow {
            name: name.clone(),
            root: inherited_root.to_string(),
            layout: None,
            panes: parse_commands(definition, None).map(|pane| vec![pane])?,
            pre_window,
        }),
    }
}

fn parse_pane(value: &Value) -> Result<TmuxinatorPane> {
    if let Some(map) = value.as_object() {
        if map.len() == 1 {
            let (label, command) = map.iter().next().unwrap();
            return parse_commands(command, Some(label.clone()));
        }
    }
    parse_commands(value, None)
}

fn parse_commands(value: &Value, label: Option<String>) -> Result<TmuxinatorPane> {
    let commands = match value {
        Value::Null => Vec::new(),
        Value::String(command) => vec![command.clone()],
        Value::Array(commands) => commands
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
        _ => return Err(anyhow!("pane command must be a string, list, or null")),
    };
    Ok(TmuxinatorPane { label, commands })
}

fn layout_for(
    panes: &[TmuxinatorPane],
    requested: Option<&str>,
    cwd: &str,
    pre_window: Option<&str>,
) -> Value {
    let blocks: Vec<Value> = panes
        .iter()
        .map(|pane| block_for(pane, cwd, pre_window))
        .collect();
    let layout = requested.unwrap_or(if blocks.len() > 1 {
        "tiled"
    } else {
        "even-horizontal"
    });
    match layout {
        "main-horizontal" if blocks.len() > 1 => split(
            "vertical",
            0.6,
            blocks[0].clone(),
            even_chain(&blocks[1..], "horizontal"),
        ),
        "main-vertical" if blocks.len() > 1 => split(
            "horizontal",
            0.6,
            blocks[0].clone(),
            even_chain(&blocks[1..], "vertical"),
        ),
        "even-horizontal" => even_chain(&blocks, "horizontal"),
        "even-vertical" => even_chain(&blocks, "vertical"),
        "tiled" => tiled(&blocks, true),
        _ => tiled(&blocks, true),
    }
}

fn block_for(pane: &TmuxinatorPane, cwd: &str, pre_window: Option<&str>) -> Value {
    let mut lines = Vec::new();
    if let Some(pre) = pre_window.filter(|value| !value.trim().is_empty()) {
        lines.push(pre.to_string());
    }
    lines.extend(
        pane.commands
            .iter()
            .filter(|command| !command.trim().is_empty())
            .cloned(),
    );
    let mut options = json!({ "cwd": cwd });
    if !lines.is_empty() {
        options["initial_input"] = Value::String(format!("{}\n", lines.join("\n")));
    }
    let mut block = json!({ "flavor": "com.superlogical.terminal.shell", "options": options });
    if let Some(label) = &pane.label {
        block["label"] = Value::String(label.clone());
    }
    json!({ "block": block })
}

fn even_chain(blocks: &[Value], direction: &str) -> Value {
    if blocks.len() <= 1 {
        return blocks.first().cloned().unwrap_or_else(
            || json!({ "block": { "flavor": "com.superlogical.terminal.shell" } }),
        );
    }
    let before = even_chain(&blocks[..blocks.len() - 1], direction);
    split(
        direction,
        (blocks.len() - 1) as f64 / blocks.len() as f64,
        before,
        blocks.last().unwrap().clone(),
    )
}

fn tiled(blocks: &[Value], horizontal: bool) -> Value {
    if blocks.len() <= 1 {
        return blocks.first().cloned().unwrap_or_else(
            || json!({ "block": { "flavor": "com.superlogical.terminal.shell" } }),
        );
    }
    let midpoint = blocks.len() / 2;
    split(
        if horizontal { "horizontal" } else { "vertical" },
        midpoint as f64 / blocks.len() as f64,
        tiled(&blocks[..midpoint], !horizontal),
        tiled(&blocks[midpoint..], !horizontal),
    )
}

fn split(direction: &str, ratio: f64, before: Value, after: Value) -> Value {
    json!({ "split": { "direction": direction, "ratio": ratio, "before": before, "after": after } })
}

fn string(value: Option<&Value>) -> Option<&str> {
    value.and_then(Value::as_str)
}

fn expand_home(path: &str) -> Result<String> {
    let home = dirs::home_dir().ok_or_else(|| anyhow!("could not find home directory"))?;
    let expanded = path
        .strip_prefix("~/")
        .map(|rest| home.join(rest))
        .or_else(|| (path == "~").then_some(home))
        .unwrap_or_else(|| PathBuf::from(path));
    Ok(expanded.to_string_lossy().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compiles_main_layout() {
        let project = TmuxinatorProject {
            name: "test".into(),
            root: "/tmp".into(),
            startup_window: None,
            startup_pane: None,
            attach: true,
            on_project_start: None,
            on_project_first_start: None,
            windows: vec![TmuxinatorWindow {
                name: "editor".into(),
                root: "/tmp".into(),
                layout: Some("main-horizontal".into()),
                pre_window: None,
                panes: vec![
                    TmuxinatorPane {
                        label: None,
                        commands: vec!["nvim".into()],
                    },
                    TmuxinatorPane {
                        label: None,
                        commands: vec![],
                    },
                ],
            }],
        };
        assert_eq!(
            project.rex_request()["initial_windows"][0]["layout"]["split"]["direction"],
            "vertical"
        );
    }
}
