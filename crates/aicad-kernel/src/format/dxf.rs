use acadrust::{CadDocument, DxfReader, DxfWriter, EntityType};
use aicad_protocol::format::{CadFormat, ParseError, SerializeError};
use aicad_protocol::{Connection, Document, Node};
use std::collections::HashMap;
use std::io::Cursor;

/// Формат DXF (ASCII/бинарный).
pub struct DxfFormat;

impl CadFormat for DxfFormat {
    fn format_id(&self) -> &'static str {
        "dxf"
    }

    fn format_name(&self) -> &'static str {
        "DXF (AutoCAD)"
    }

    fn can_parse(&self, data: &[u8]) -> bool {
        data.starts_with(b"  0\r\nSECTION")
            || data.starts_with(b"  0\nSECTION")
            || data.starts_with(b"AutoCAD Binary DXF")
    }

    fn parse(&self, data: &[u8]) -> Result<Document, ParseError> {
        let cursor = Cursor::new(data.to_vec());
        let cad = DxfReader::from_reader(cursor)
            .map_err(|e| ParseError::InvalidData(e.to_string()))?
            .read()
            .map_err(|e| ParseError::InvalidData(e.to_string()))?;
        Ok(cad_to_document(&cad))
    }

    fn serialize(&self, doc: &Document) -> Result<Vec<u8>, SerializeError> {
        let cad = document_to_cad(doc)?;
        DxfWriter::new(&cad)
            .write_to_vec()
            .map_err(|e| SerializeError::Serialization(e.to_string()))
    }
}

/// DXF → Document: `Insert` → `Node`, `Line` → `Connection` (по ближайшим `Insert`).
pub fn cad_to_document(cad: &CadDocument) -> Document {
    let mut nodes = Vec::new();
    let mut connections = Vec::new();
    let mut inserts: HashMap<String, (f64, f64)> = HashMap::new();

    // 1. INSERT (блок) → Node.
    for entity in cad.entities() {
        if let EntityType::Insert(insert) = entity {
            let id = format!("insert-{:?}", insert.common.handle);
            let (x, y) = (insert.insert_point.x, insert.insert_point.y);
            nodes.push(Node {
                id: id.clone(),
                kind: insert.block_name.clone(),
                x,
                y,
            });
            inserts.insert(id, (x, y));
        }
    }

    // 2. LINE → Connection (по ближайшим INSERT).
    for entity in cad.entities() {
        if let EntityType::Line(line) = entity {
            let from = nearest_insert(&inserts, line.start.x, line.start.y);
            let to = nearest_insert(&inserts, line.end.x, line.end.y);
            if let (Some(from), Some(to)) = (from, to) {
                connections.push(Connection {
                    id: format!("line-{:?}", line.common.handle),
                    from,
                    to,
                });
            }
        }
        if let EntityType::LwPolyline(poly) = entity {
            if let (Some(first), Some(last)) = (poly.vertices.first(), poly.vertices.last()) {
                let from = nearest_insert(&inserts, first.location.x, first.location.y);
                let to = nearest_insert(&inserts, last.location.x, last.location.y);
                if let (Some(from), Some(to)) = (from, to) {
                    connections.push(Connection {
                        id: format!("lwpoly-{:?}", poly.common.handle),
                        from,
                        to,
                    });
                }
            }
        }
        if let EntityType::Circle(c) = entity {
            nodes.push(Node {
                id: format!("circle-{:?}", c.common.handle),
                kind: "circle".into(),
                x: c.center.x,
                y: c.center.y,
            });
        }
        if let EntityType::Arc(a) = entity {
            nodes.push(Node {
                id: format!("arc-{:?}", a.common.handle),
                kind: "arc".into(),
                x: a.center.x,
                y: a.center.y,
            });
        }
        if let EntityType::Text(t) = entity {
            nodes.push(Node {
                id: format!("text-{:?}", t.common.handle),
                kind: format!("text:{}", t.value),
                x: t.insertion_point.x,
                y: t.insertion_point.y,
            });
        }
    }

    Document {
        format_version: 1,
        document_id: "dxf-import".into(),
        title: "Imported DXF".into(),
        nodes,
        connections,
    }
}

/// Находит ближайший INSERT к точке (в пределах порога).
fn nearest_insert(inserts: &HashMap<String, (f64, f64)>, x: f64, y: f64) -> Option<String> {
    let threshold = 50.0;
    inserts
        .iter()
        .map(|(id, (ix, iy))| (id.clone(), ((ix - x).powi(2) + (iy - y).powi(2)).sqrt()))
        .filter(|(_, dist)| *dist <= threshold)
        .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap())
        .map(|(id, _)| id)
}

/// Document → DXF: `Node` → `Insert`, `Connection` → `Line`.
pub fn document_to_cad(doc: &Document) -> Result<CadDocument, SerializeError> {
    let mut cad = CadDocument::new();
    for node in &doc.nodes {
        let insert = acadrust::entities::Insert::new(
            &node.kind,
            acadrust::types::Vector3::new(node.x, node.y, 0.0),
        );
        cad.add_entity(EntityType::Insert(insert))
            .map_err(|e| SerializeError::Serialization(e.to_string()))?;
    }
    for conn in &doc.connections {
        let from = doc.nodes.iter().find(|n| n.id == conn.from);
        let to = doc.nodes.iter().find(|n| n.id == conn.to);
        if let (Some(from), Some(to)) = (from, to) {
            let line = acadrust::Line::from_coords(from.x, from.y, 0.0, to.x, to.y, 0.0);
            cad.add_entity(EntityType::Line(line))
                .map_err(|e| SerializeError::Serialization(e.to_string()))?;
        }
    }
    Ok(cad)
}

#[cfg(test)]
mod tests {
    use super::*;
    use acadrust::entities::Insert;
    use acadrust::types::Vector3;
    use acadrust::{Arc, CadDocument, Circle, DxfWriter, EntityType, Line};

    fn minimal_dxf() -> Vec<u8> {
        let mut cad = CadDocument::new();
        let insert = Insert::new("pump", Vector3::new(0.0, 0.0, 0.0));
        cad.add_entity(EntityType::Insert(insert)).unwrap();
        let line = Line::from_coords(0.0, 0.0, 0.0, 100.0, 0.0, 0.0);
        cad.add_entity(EntityType::Line(line)).unwrap();
        DxfWriter::new(&cad).write_to_vec().unwrap()
    }

    #[test]
    fn can_parse_dxf_signature() {
        let dxf = minimal_dxf();
        assert!(DxfFormat.can_parse(&dxf));
    }

    #[test]
    fn parse_minimal_dxf() {
        let dxf = minimal_dxf();
        let doc = DxfFormat.parse(&dxf).unwrap();
        assert!(!doc.nodes.is_empty());
    }

    #[test]
    fn parse_dxf_with_arc_circle_text() {
        let mut cad = CadDocument::new();
        cad.add_entity(EntityType::Arc(Arc::from_coords(0.0, 0.0, 0.0, 10.0, 0.0, 1.0))).unwrap();
        cad.add_entity(EntityType::Circle(Circle::new())).unwrap();
        let dxf = DxfWriter::new(&cad).write_to_vec().unwrap();
        let doc = DxfFormat.parse(&dxf).unwrap();
        assert!(doc.nodes.iter().any(|n| n.kind == "arc"));
        assert!(doc.nodes.iter().any(|n| n.kind == "circle"));
    }
}
