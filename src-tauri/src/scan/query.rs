//! Read-only views over a finished `Tree`. The UI never receives the whole
//! tree; it pulls one directory level (or one search page) at a time, so a
//! multi-million-entry scan costs a few KB per interaction instead of a single
//! huge JSON payload.

use std::collections::HashMap;

use rayon::prelude::*;
use serde::Serialize;

use super::tree::{NodeId, NodeKind, Tree};
use crate::error::AppResult;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeInfo {
    pub id: NodeId,
    pub name: String,
    pub kind: NodeKind,
    pub size: u64,
    pub files: u64,
    pub dirs: u64,
    pub child_count: u32,
    pub unreadable: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Crumb {
    pub id: NodeId,
    pub name: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DirListing {
    pub node: NodeInfo,
    pub path: String,
    pub ancestors: Vec<Crumb>,
    pub children: Vec<NodeInfo>,
    /// Children beyond `limit` are folded into these two numbers so the UI can
    /// show an honest "N more items, X bytes" row.
    pub rest_count: u32,
    pub rest_size: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    pub node: NodeInfo,
    pub parent_id: NodeId,
    pub path: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionStat {
    pub extension: String,
    pub size: u64,
    pub files: u64,
}

pub fn info(tree: &Tree, id: NodeId) -> AppResult<NodeInfo> {
    let n = tree.node(id)?;
    Ok(NodeInfo {
        id,
        name: n.name.to_string(),
        kind: n.kind,
        size: n.size,
        files: n.files,
        dirs: n.dirs,
        child_count: n.children.len() as u32,
        unreadable: n.unreadable,
    })
}

pub fn list_dir(tree: &Tree, id: NodeId, limit: usize) -> AppResult<DirListing> {
    let node = tree.node(id)?;
    let shown = node.children.len().min(limit);
    let children = node.children[..shown]
        .iter()
        .map(|&c| info(tree, c))
        .collect::<AppResult<Vec<_>>>()?;
    let rest = &node.children[shown..];
    let rest_size = rest.iter().map(|&c| tree.nodes[c as usize].size).sum();

    let ancestors = tree
        .ancestry(id)?
        .into_iter()
        .map(|a| Crumb {
            id: a,
            name: tree.nodes[a as usize].name.to_string(),
        })
        .collect();

    Ok(DirListing {
        node: info(tree, id)?,
        path: tree.path_of(id)?.display().to_string(),
        ancestors,
        children,
        rest_count: rest.len() as u32,
        rest_size,
    })
}

/// Case-insensitive substring match on names, largest first.
///
/// A linear parallel pass is fast enough (well under 100 ms for a few million
/// nodes) that a prebuilt index isn't worth its memory.
pub fn search(tree: &Tree, query: &str, within: NodeId, limit: usize) -> AppResult<Vec<SearchHit>> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return Ok(Vec::new());
    }
    let subtree = descendant_range_check(tree, within)?;

    let mut hits: Vec<NodeId> = (1..tree.nodes.len() as NodeId)
        .into_par_iter()
        .filter(|&i| {
            let n = &tree.nodes[i as usize];
            n.name.to_lowercase().contains(&needle) && subtree(i)
        })
        .collect();

    hits.par_sort_unstable_by(|&a, &b| {
        tree.nodes[b as usize]
            .size
            .cmp(&tree.nodes[a as usize].size)
    });
    hits.truncate(limit);

    hits.into_iter()
        .map(|id| {
            Ok(SearchHit {
                node: info(tree, id)?,
                parent_id: tree.nodes[id as usize].parent,
                path: tree.path_of(id)?.display().to_string(),
            })
        })
        .collect()
}

/// Returns a predicate telling whether a node lies under `within`.
fn descendant_range_check(
    tree: &Tree,
    within: NodeId,
) -> AppResult<impl Fn(NodeId) -> bool + Sync + '_> {
    tree.node(within)?;
    Ok(move |mut id: NodeId| {
        if within == 0 {
            return true;
        }
        // Depth-first insertion order means every descendant of `within` has a
        // larger index, so we can stop climbing as soon as we drop below it.
        while id != super::tree::NO_PARENT && id >= within {
            if id == within {
                return true;
            }
            id = tree.nodes[id as usize].parent;
        }
        false
    })
}

/// Bytes per file extension under `id`, largest first.
pub fn extensions(tree: &Tree, id: NodeId, limit: usize) -> AppResult<Vec<ExtensionStat>> {
    tree.node(id)?;
    let mut acc: HashMap<String, (u64, u64)> = HashMap::new();
    let mut stack = vec![id];
    while let Some(cur) = stack.pop() {
        let n = &tree.nodes[cur as usize];
        match n.kind {
            NodeKind::File => {
                let ext = match n.name.rsplit_once('.') {
                    Some((stem, ext)) if !stem.is_empty() && ext.len() <= 12 => ext.to_lowercase(),
                    _ => String::new(),
                };
                let e = acc.entry(ext).or_default();
                e.0 += n.size;
                e.1 += 1;
            }
            NodeKind::Dir => stack.extend_from_slice(&n.children),
            NodeKind::Link => {}
        }
    }
    let mut out: Vec<ExtensionStat> = acc
        .into_iter()
        .map(|(extension, (size, files))| ExtensionStat {
            extension,
            size,
            files,
        })
        .collect();
    out.sort_unstable_by_key(|s| std::cmp::Reverse(s.size));
    out.truncate(limit);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::tree::build_tree;
    use std::sync::{atomic::AtomicBool, Arc};

    fn sample() -> (tempfile::TempDir, Tree) {
        let tmp = tempfile::tempdir().unwrap();
        let r = tmp.path();
        std::fs::create_dir_all(r.join("logs/old")).unwrap();
        std::fs::write(r.join("logs/app.log"), vec![0; 40]).unwrap();
        std::fs::write(r.join("logs/old/App.LOG"), vec![0; 60]).unwrap();
        std::fs::write(r.join("photo.jpg"), vec![0; 10]).unwrap();
        let tree = build_tree(r, &Arc::new(AtomicBool::new(false)), |_, _| {}).unwrap();
        (tmp, tree)
    }

    #[test]
    fn search_is_case_insensitive_and_sorted() {
        let (_t, tree) = sample();
        let hits = search(&tree, "app.log", 0, 10).unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].node.size, 60);
    }

    #[test]
    fn search_respects_subtree() {
        let (_t, tree) = sample();
        let old = tree.nodes.iter().position(|n| &*n.name == "old").unwrap() as NodeId;
        let hits = search(&tree, "log", old, 10).unwrap();
        assert_eq!(hits.len(), 1);
    }

    #[test]
    fn listing_folds_overflow() {
        let (_t, tree) = sample();
        let listing = list_dir(&tree, 0, 1).unwrap();
        assert_eq!(listing.children.len(), 1);
        assert_eq!(listing.rest_count, 1);
        assert_eq!(listing.rest_size, 10);
    }

    #[test]
    fn extension_breakdown() {
        let (_t, tree) = sample();
        let ext = extensions(&tree, 0, 5).unwrap();
        assert_eq!(ext[0].extension, "log");
        assert_eq!(ext[0].size, 100);
        assert_eq!(ext[0].files, 2);
    }
}
