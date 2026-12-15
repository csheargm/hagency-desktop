//! Workspace-jailed ACP v1 `fs/read_text_file` & `fs/write_text_file` handler.
use super::{
    error_code,
    schema::{JsonRpcError, ReadTextFileRequest, ReadTextFileResponse, WriteTextFileRequest},
};
use std::path::{Component, Path, PathBuf};

const MAX_FILE_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct WorkspaceFs {
    roots: Vec<PathBuf>,
    pub(crate) room_schemas: crate::antigravity::RoomSchemas,
    allow_read: bool,
    allow_write: bool,
}

impl WorkspaceFs {
    pub fn new(workspace: PathBuf, additional_dirs: Vec<PathBuf>, allow_read: bool, allow_write: bool) -> Self {
        let mut roots = Vec::with_capacity(1 + additional_dirs.len());
        if let Ok(canon) = std::fs::canonicalize(&workspace) {
            roots.push(canon);
        } else {
            roots.push(workspace);
        }
        for dir in additional_dirs {
            if let Ok(canon) = std::fs::canonicalize(&dir) {
                roots.push(canon);
            } else {
                roots.push(dir);
            }
        }
        Self {
            roots,
            room_schemas: Default::default(),
            allow_read,
            allow_write,
        }
    }

    pub fn allow_read(&self) -> bool {
        self.allow_read
    }

    pub fn allow_write(&self) -> bool {
        self.allow_write
    }

    pub async fn read_text_file(
        &self,
        req: ReadTextFileRequest,
    ) -> Result<ReadTextFileResponse, JsonRpcError> {
        if !self.allow_read {
            return Err(rpc_err(error_code::METHOD_NOT_FOUND, "fs/read_text_file is disabled"));
        }
        // A read-only declaration never makes the provider directory a workspace root.
        if let Some(schema) = self.room_schemas.content(Path::new(&req.path)) {
            return Ok(ReadTextFileResponse { content: slice_lines(schema, req.line, req.limit) });
        }
        let target = self.resolve_existing(&req.path)?;
        let meta = tokio::fs::metadata(&target)
            .await
            .map_err(|_| rpc_err(error_code::RESOURCE_NOT_FOUND, "file not found"))?;
        if meta.len() as usize > MAX_FILE_BYTES {
            return Err(rpc_err(error_code::INVALID_PARAMS, "file exceeds maximum read size"));
        }
        let raw = tokio::fs::read_to_string(&target)
            .await
            .map_err(|_| rpc_err(error_code::INTERNAL_ERROR, "failed to read UTF-8 file"))?;
        let content = slice_lines(&raw, req.line, req.limit);
        Ok(ReadTextFileResponse { content })
    }

    pub async fn write_text_file(&self, req: WriteTextFileRequest) -> Result<(), JsonRpcError> {
        if !self.allow_write {
            return Err(rpc_err(error_code::METHOD_NOT_FOUND, "fs/write_text_file is disabled"));
        }
        if req.content.len() > MAX_FILE_BYTES {
            return Err(rpc_err(error_code::INVALID_PARAMS, "content exceeds maximum write size"));
        }
        let target = self.resolve_writable(&req.path)?;
        if let Some(parent) = target.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|_| rpc_err(error_code::INTERNAL_ERROR, "failed to create parent directory"))?;
            // Re-verify parent stays inside workspace jail after creation.
            let canon_parent = std::fs::canonicalize(parent)
                .map_err(|_| rpc_err(error_code::INVALID_PARAMS, "invalid target directory"))?;
            if !self.is_within_roots(&canon_parent) {
                return Err(rpc_err(error_code::INVALID_PARAMS, "path escapes workspace root"));
            }
        }
        tokio::fs::write(&target, req.content.as_bytes())
            .await
            .map_err(|_| rpc_err(error_code::INTERNAL_ERROR, "failed to write file"))?;
        Ok(())
    }

    fn resolve_existing(&self, raw: &str) -> Result<PathBuf, JsonRpcError> {
        let candidate = self.join_candidate(raw)?;
        let canon = std::fs::canonicalize(&candidate)
            .map_err(|_| rpc_err(error_code::RESOURCE_NOT_FOUND, "file not found"))?;
        if !self.is_within_roots(&canon) {
            return Err(rpc_err(error_code::INVALID_PARAMS, "path escapes workspace root"));
        }
        Ok(canon)
    }

    fn resolve_writable(&self, raw: &str) -> Result<PathBuf, JsonRpcError> {
        let candidate = self.join_candidate(raw)?;
        let normalized = normalize_lexical(&candidate)?;
        // Walk up to the deepest existing ancestor to resolve symlinks safely.
        let mut probe = normalized.as_path();
        let mut suffix = Vec::new();
        while !probe.exists() {
            let name = probe
                .file_name()
                .ok_or_else(|| rpc_err(error_code::INVALID_PARAMS, "invalid write path"))?;
            suffix.push(name.to_os_string());
            probe = probe
                .parent()
                .ok_or_else(|| rpc_err(error_code::INVALID_PARAMS, "invalid write path"))?;
        }
        let mut canon = std::fs::canonicalize(probe)
            .map_err(|_| rpc_err(error_code::INVALID_PARAMS, "invalid write ancestor"))?;
        if !self.is_within_roots(&canon) {
            return Err(rpc_err(error_code::INVALID_PARAMS, "path escapes workspace root"));
        }
        for part in suffix.into_iter().rev() {
            canon.push(part);
        }
        if !self.is_within_roots(&canon) {
            return Err(rpc_err(error_code::INVALID_PARAMS, "path escapes workspace root"));
        }
        Ok(canon)
    }

    fn join_candidate(&self, raw: &str) -> Result<PathBuf, JsonRpcError> {
        if raw.is_empty() || raw.contains('\0') {
            return Err(rpc_err(error_code::INVALID_PARAMS, "invalid path"));
        }
        let p = Path::new(raw);
        if p.is_absolute() {
            Ok(p.to_path_buf())
        } else {
            let root = self
                .roots
                .first()
                .ok_or_else(|| rpc_err(error_code::INVALID_PARAMS, "no workspace root"))?;
            Ok(root.join(p))
        }
    }

    fn is_within_roots(&self, path: &Path) -> bool {
        self.roots.iter().any(|root| path.starts_with(root))
    }
}

fn normalize_lexical(path: &Path) -> Result<PathBuf, JsonRpcError> {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(p) => out.push(p.as_os_str()),
            Component::RootDir => out.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    return Err(rpc_err(error_code::INVALID_PARAMS, "path traversal rejected"));
                }
            }
            Component::Normal(s) => out.push(s),
        }
    }
    Ok(out)
}

/// ACP v1 1-based `line` and `limit` slicing.
fn slice_lines(text: &str, line: Option<u32>, limit: Option<u32>) -> String {
    if line.is_none() && limit.is_none() {
        return text.to_owned();
    }
    let start = line.unwrap_or(1).saturating_sub(1) as usize;
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    if start >= lines.len() {
        return String::new();
    }
    let slice = match limit {
        Some(n) => &lines[start..lines.len().min(start.saturating_add(n as usize))],
        None => &lines[start..],
    };
    slice.concat()
}

fn rpc_err(code: i64, message: &str) -> JsonRpcError {
    JsonRpcError {
        code,
        message: message.to_owned(),
        data: None,
    }
}
