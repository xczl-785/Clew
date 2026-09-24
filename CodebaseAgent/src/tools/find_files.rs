use super::*;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FindFilesArguments {
    #[serde(default = "default_path")]
    path: String,
    #[serde(default)]
    query: String,
    #[serde(default)]
    extensions: Vec<String>,
    #[serde(default = "default_list_limit")]
    limit: usize,
    #[serde(default)]
    offset: usize,
}

#[derive(Serialize)]
struct FindFilesResponse {
    path: String,
    offset: usize,
    returned: usize,
    next_offset: Option<usize>,
    truncated: bool,
    skipped_entries: usize,
    files: Vec<String>,
}

impl ToolRegistry {
    pub(super) fn find_files(
        &self,
        arguments: &str,
        cancellation: &TurnCancellation,
    ) -> ToolResult {
        if cancellation.is_cancelled() {
            return cancelled();
        }
        let arguments: FindFilesArguments = match parse_arguments(arguments) {
            Ok(arguments) => arguments,
            Err(result) => return result,
        };
        if arguments.limit == 0 || arguments.limit > MAXIMUM_LIST_ENTRIES {
            return failure("InvalidArguments", "limit must be between 1 and 500");
        }
        if self.repository.is_excluded(&arguments.path) {
            return failure("AccessDenied", "path is excluded from repository tools");
        }
        let entries = match self.repository.list_directory(&arguments.path) {
            Ok(entries) => entries,
            Err(error) => return repository_failure(error),
        };
        // A stack of sorted directory iterators gives deterministic depth-first
        // traversal without collecting all matching paths in the repository.
        // RepositoryBinding remains the only filesystem and path-safety owner.
        let mut pending = vec![entries.into_iter()];
        let mut remaining_offset = arguments.offset;
        let mut response = FindFilesResponse {
            path: display_scope(&arguments.path),
            offset: arguments.offset,
            returned: 0,
            next_offset: None,
            truncated: false,
            skipped_entries: 0,
            files: Vec::new(),
        };
        while let Some(directory) = pending.last_mut() {
            if cancellation.is_cancelled() {
                return cancelled();
            }
            let Some(entry) = directory.next() else {
                pending.pop();
                continue;
            };
            let path = entry.relative_path();
            if self.repository.is_excluded(path) {
                response.skipped_entries += 1;
                continue;
            }
            match entry.kind() {
                RepositoryEntryKind::Directory => {
                    let children = match self.repository.list_directory(path) {
                        Ok(entries) => entries,
                        Err(error) => return repository_failure(error),
                    };
                    pending.push(children.into_iter());
                }
                RepositoryEntryKind::File => {
                    let path_text = slash_path(path);
                    if !path_text.contains(&arguments.query)
                        || !extension_matches(path, &arguments.extensions)
                    {
                        continue;
                    }
                    if remaining_offset > 0 {
                        remaining_offset -= 1;
                        continue;
                    }
                    if response.files.len() == arguments.limit {
                        response.truncated = true;
                        break;
                    }
                    response.files.push(path_text);
                }
                RepositoryEntryKind::Symlink | RepositoryEntryKind::Other => {
                    response.skipped_entries += 1;
                }
            }
        }
        response.returned = response.files.len();
        response.next_offset = response
            .truncated
            .then(|| response.offset + response.returned);
        let content = serialize_bounded(&mut response, |response| {
            response.truncated = true;
            if response.files.pop().is_some() {
                response.returned = response.files.len();
                response.next_offset = Some(response.offset + response.returned);
                return true;
            }
            shrink_string(&mut response.path)
        });
        ToolResult::success(content)
    }
}

pub(super) fn specification() -> ToolSpec {
    ToolSpec::new(
        "find_files",
        "Recursively find regular files within a repository directory, without reading contents or following discovered symlinks. Prefer this to walking directories one call at a time when locating files. query is a case-sensitive literal substring of the repository-relative slash-separated path (not a glob); empty matches all paths. extensions is an optional case-sensitive suffix filter (rs or .rs). Results use depth-first traversal with each directory sorted by path. If truncated, narrow the query or repeat with next_offset and identical filters. Offsets assume unchanged repository contents; skipped_entries counts only visited excluded/link/other entries, not the whole repository. Output is limited to 32 KiB.",
        json!({
            "type": "object",
            "properties": {
                "path": { "type": "string", "default": "." },
                "query": { "type": "string", "default": "" },
                "extensions": { "type": "array", "items": { "type": "string" }, "default": [] },
                "limit": { "type": "integer", "minimum": 1, "maximum": MAXIMUM_LIST_ENTRIES, "default": DEFAULT_LIST_ENTRIES },
                "offset": { "type": "integer", "minimum": 0, "default": 0 }
            },
            "additionalProperties": false
        }),
    )
}
