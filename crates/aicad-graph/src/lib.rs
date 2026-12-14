/// graph не знает ни про JSON, ни про SQL, ни про HTTP. Он проверяет структуру и возвращает список проблем.
use aicad_protocol::Document;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingNode {
    pub connection_id: String,
    pub node_id: String,
}

#[derive(Debug, Default)]
pub struct GraphDiagnostics {
    pub missing_nodes: Vec<MissingNode>,
}

impl GraphDiagnostics {
    pub fn is_empty(&self) -> bool {
        self.missing_nodes.is_empty()
    }
}

/// Проверяет, что все `from`/`to` в connections ссылаются на существующие узлы.
/// Не решает, валиден ли документ — это делает kernel.
pub fn check_connections(doc: &Document) -> GraphDiagnostics {
    let node_ids: std::collections::HashSet<&str> =
        doc.nodes.iter().map(|n| n.id.as_str()).collect();

    let mut diags = GraphDiagnostics::default();
    for conn in &doc.connections {
        if !node_ids.contains(conn.from.as_str()) {
            diags.missing_nodes.push(MissingNode {
                connection_id: conn.id.clone(),
                node_id: conn.from.clone(),
            });
        }
        if !node_ids.contains(conn.to.as_str()) {
            diags.missing_nodes.push(MissingNode {
                connection_id: conn.id.clone(),
                node_id: conn.to.clone(),
            });
        }
    }
    diags
}

#[cfg(test)]
mod tests {
    use super::*;
    use aicad_protocol::{Connection, Node};

    fn sample_doc() -> Document {
        Document {
            format_version: 1,
            document_id: "d1".into(),
            title: "t".into(),
            nodes: vec![
                Node {
                    id: "a".into(),
                    kind: "pump".into(),
                    x: 0.0,
                    y: 0.0,
                },
                Node {
                    id: "b".into(),
                    kind: "tank".into(),
                    x: 1.0,
                    y: 1.0,
                },
            ],
            connections: vec![Connection {
                id: "c1".into(),
                from: "a".into(),
                to: "b".into(),
            }],
        }
    }

    #[test]
    fn valid_doc_has_no_diagnostics() {
        let diags = check_connections(&sample_doc());
        assert!(diags.is_empty());
    }

    #[test]
    fn missing_node_is_reported() {
        let mut doc = sample_doc();
        doc.connections[0].to = "zzz".into();
        let diags = check_connections(&doc);
        assert_eq!(diags.missing_nodes.len(), 1);
        assert_eq!(diags.missing_nodes[0].node_id, "zzz");
    }
}
