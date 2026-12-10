// SPDX-License-Identifier: MIT OR Apache-2.0
//! The node of a request (3.10). The server calls these functions to find the node of a path, of a
//! pair view and of a run. The node comes from the volume and from the path, never from a value
//! that the caller can forge (3.8).

use pupitre_core::folder::model::{InventoryName, RelPath};

use super::Node;

/// The node of a file path (3.10, first two bullets). A file under `<inventories_dir>/<inventory>/`
/// maps to the node of that inventory, also when the folder does not exist. Each other file maps to
/// the volume node. The actions are `file.read` and `file.write`.
///
/// A path with the inventory name in the position of the file (`<inventories_dir>/<name>`) is not a
/// file under the inventory, so it maps to the volume node. A name that breaks 2.1 does not make an
/// inventory node: the volume node asks the question, and the route refuses the path later.
pub fn file_node(volume: &str, inventories_dir: &RelPath, path: &RelPath) -> Node {
    let dir: Vec<&str> = inventories_dir.segments().collect();
    let parts: Vec<&str> = path.segments().collect();
    if parts.len() > dir.len() + 1
        && parts[..dir.len()] == dir[..]
        && let Ok(name) = InventoryName::parse(parts[dir.len()])
    {
        return Node::Inventory { volume: volume.to_owned(), inventory: name.as_str().to_owned() };
    }
    Node::Volume(volume.to_owned())
}

/// The nodes of the files of one request, each node one time, in the order of the nodes. A request
/// that names files of more than one node asks one question for each node (3.10).
pub fn files_nodes<'a>(
    volume: &str,
    inventories_dir: &RelPath,
    paths: impl IntoIterator<Item = &'a RelPath>,
) -> Vec<Node> {
    let mut nodes: Vec<Node> = paths.into_iter().map(|p| file_node(volume, inventories_dir, p)).collect();
    nodes.sort();
    nodes.dedup();
    nodes
}

/// The nodes of a pair view, a plan, the host variables and the Ansible options (3.10, third bullet):
/// the volume node and the inventory node. Each one needs `file.read`.
pub fn view_nodes(volume: &str, inventory: &str) -> [Node; 2] {
    [Node::Volume(volume.to_owned()), Node::Inventory { volume: volume.to_owned(), inventory: inventory.to_owned() }]
}

/// The pair node of a run request, and the node of `Stop` (3.10): the playbook under the inventory.
pub fn pair_node(volume: &str, inventory: &str, playbook: &str) -> Node {
    Node::Playbook { volume: volume.to_owned(), inventory: inventory.to_owned(), playbook: playbook.to_owned() }
}

/// The node of a run read (3.10): the inventory that the run record names.
pub fn run_node(volume: &str, inventory: &str) -> Node {
    Node::Inventory { volume: volume.to_owned(), inventory: inventory.to_owned() }
}
