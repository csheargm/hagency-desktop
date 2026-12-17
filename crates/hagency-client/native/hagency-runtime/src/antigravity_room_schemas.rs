//! agy loads MCP declarations lazily, via a read_file request for a JSON
//! descriptor in its private app directory. Only expose our published schemas.
use crate::acp::schema::{ToolCallInfo, ToolKind};
use crate::room_tools::RoomTools;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Default, Clone, Debug)]
pub struct RoomSchemas(BTreeMap<PathBuf, String>);

impl RoomSchemas {
    pub(crate) fn new(gemini: &Path, tools: RoomTools) -> Self {
        let dir = gemini
            .join(super::ISOLATED_APP_DATA_SUBDIR)
            .join("mcp/hagency_matrix");
        let mut files = BTreeMap::new();
        for definition in tools.definitions() {
            let name = definition["name"].as_str().expect("static room tool name");
            let document = json!({
                "name": name,
                "description": definition["description"],
                "parameters": definition["inputSchema"],
            });
            files.insert(dir.join(format!("{name}.json")), document.to_string());
        }
        Self(files)
    }

    pub(crate) fn content(&self, path: &Path) -> Option<&str> {
        self.0.get(path).map(String::as_str)
    }

    pub fn is_descriptor_read(&self, tool: &ToolCallInfo) -> bool {
        if self.0.is_empty()
            || tool.kind != Some(ToolKind::Read)
            || tool
                .name
                .as_deref()
                .is_some_and(|n| !matches!(n, "" | "read_file"))
        {
            return false;
        }
        let mut paths = tool
            .locations
            .iter()
            .map(|loc| loc.path.as_str())
            .collect::<Vec<_>>();
        for input in [&tool.raw_input, &tool.args].into_iter().flatten() {
            let Some(fields) = input.as_object() else {
                return false;
            };
            for (key, value) in fields {
                match key.as_str() {
                    "Path" | "path" | "file_path" | "TargetFile" | "AbsolutePath" | "FilePath" => {
                        let Some(path) = value.as_str() else {
                            return false;
                        };
                        paths.push(path);
                    }
                    "BypassSandbox" | "bypassSandbox" if value == false => {}
                    "StartLine" | "EndLine" | "Offset" | "Limit" | "line" | "limit"
                        if value.is_u64() => {}
                    "Description" | "Reason" | "description" if value.is_string() => {}
                    _ => return false,
                }
            }
        }
        let Some(first) = paths.first() else {
            return false;
        };
        let target = Path::new(first);
        let Some(expected) = self.content(target) else {
            return false;
        };
        if paths.iter().any(|p| Path::new(p) != target) {
            return false;
        }

        // agy may perform the read itself. Reject links and replaced files,
        // even if the requested leaf has the advertised name.
        if target
            .ancestors()
            .take(5)
            .any(|p| std::fs::symlink_metadata(p).map_or(true, |m| m.is_symlink()))
        {
            return false;
        }
        let Ok(metadata) = std::fs::metadata(target) else {
            return false;
        };
        if !metadata.is_file() || metadata.len() > 64 * 1024 {
            return false;
        }
        let Ok(bytes) = std::fs::read(target) else {
            return false;
        };
        let Ok(expected) = serde_json::from_str::<Value>(expected) else { return false };
        serde_json::from_slice::<Value>(&bytes).is_ok_and(|actual| actual == expected)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_room_schema_read_is_bound_to_the_published_file_and_operation() {
        let temp = tempfile::tempdir().unwrap();
        let schemas = RoomSchemas::new(temp.path(), RoomTools::history_and_files());
        let path = temp
            .path()
            .join("hagency-run/mcp/hagency_matrix/receive_file.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let body = schemas.content(&path).unwrap();
        std::fs::write(&path, body).unwrap();
        let mut read: ToolCallInfo = serde_json::from_value(json!({
            "toolCallId":"r1", "name":"read_file", "kind":"read",
            "rawInput":{"Path":path}, "locations":[{"path":path}]
        }))
        .unwrap();
        assert!(schemas.is_descriptor_read(&read));
        assert!(!RoomSchemas::new(temp.path(), RoomTools::history()).is_descriptor_read(&read));
        read.kind = Some(ToolKind::Edit);
        assert!(!schemas.is_descriptor_read(&read));
        read.kind = Some(ToolKind::Read);
        read.args = Some(json!({"BypassSandbox":true}));
        assert!(!schemas.is_descriptor_read(&read));
        read.args = Some(json!({"Path":"/outside"}));
        assert!(!schemas.is_descriptor_read(&read));
        read.args = None;
        std::fs::write(&path, "{}").unwrap();
        assert!(!schemas.is_descriptor_read(&read));
        #[cfg(unix)]
        {
            let other = temp.path().join("external.json");
            std::fs::write(&other, body).unwrap();
            std::fs::remove_file(&path).unwrap();
            std::os::unix::fs::symlink(other, &path).unwrap();
            assert!(!schemas.is_descriptor_read(&read));
        }
    }

    #[test]
    fn antigravity_room_schemas_publish_memory_tools_only_when_enabled() {
        let temp = tempfile::tempdir().unwrap();
        let enabled = RoomSchemas::new(
            temp.path(),
            RoomTools::history_and_files()
                .with_timers()
                .with_roles()
                .with_memory()
                .with_skills(),
        );
        let disabled = RoomSchemas::new(temp.path(), RoomTools::history_and_files());
        for tool in ["memory_list", "memory_propose", "skill_read", "skill_propose"] {
            let path = temp
                .path()
                .join(format!("hagency-run/mcp/hagency_matrix/{tool}.json"));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let body = enabled.content(&path).expect("memory schema advertised");
            assert!(disabled.content(&path).is_none());
            std::fs::write(&path, body).unwrap();
            let read: ToolCallInfo = serde_json::from_value(json!({
                "toolCallId": format!("r_{tool}"),
                "name": "read_file",
                "kind": "read",
                "rawInput": {"Path": path},
                "locations": [{"path": path}]
            }))
            .unwrap();
            assert!(enabled.is_descriptor_read(&read));
            assert!(!disabled.is_descriptor_read(&read));
        }
    }
}
