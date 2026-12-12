//! Native projections of standard serialized JMX collection/open-data values.

use std::{collections::BTreeMap, rc::Rc};

use crate::error::Result;

use super::{Value, invalid};

type Fields = BTreeMap<String, Rc<Value>>;
type Entry = (Rc<Value>, Rc<Value>);

fn pieces(annotations: &[Rc<Value>]) -> (Vec<u8>, Vec<Rc<Value>>) {
    let mut header = Vec::new();
    let mut values = Vec::new();
    for value in annotations {
        if let Value::Block(bytes) = value.as_ref() {
            header.extend_from_slice(bytes);
        } else {
            values.push(value.clone());
        }
    }
    (header, values)
}

fn count(header: &[u8], offset: usize, length: usize) -> Result<usize> {
    if header.len() != length {
        return Err(invalid("collection custom header length"));
    }
    let bytes = header
        .get(offset..offset + 4)
        .ok_or_else(|| invalid("collection count"))?;
    let count =
        u32::from_be_bytes(bytes.try_into().map_err(|_| invalid("collection count"))?) as usize;
    if count > 100_000 {
        return Err(invalid("collection count limit"));
    }
    Ok(count)
}

fn json_array(
    values: &[Rc<Value>],
    remaining: &mut usize,
    depth: usize,
) -> Result<serde_json::Value> {
    values
        .iter()
        .map(|value| value.json_bounded(remaining, depth + 1))
        .collect::<Result<Vec<_>>>()
        .map(Into::into)
}

fn entries(value: &Value) -> Result<Vec<Entry>> {
    let Value::Object {
        class,
        annotations,
        fields,
    } = value
    else {
        return Err(invalid("map object"));
    };
    if matches!(class.as_str(), "java.util.Collections$EmptyMap") {
        return Ok(Vec::new());
    }
    if class == "java.util.Collections$SingletonMap" {
        return Ok(vec![(
            fields
                .get("k")
                .ok_or_else(|| invalid("singleton map key"))?
                .clone(),
            fields
                .get("v")
                .ok_or_else(|| invalid("singleton map value"))?
                .clone(),
        )]);
    }
    if (class.contains("Unmodifiable") || class.contains("Synchronized"))
        && let Some(value) = fields.get("m")
    {
        return entries(value);
    }
    let (header, values) = pieces(annotations);
    let expected = match class.as_str() {
        "java.util.TreeMap" | "java.util.IdentityHashMap" => count(&header, 0, 4)?,
        "java.util.HashMap"
        | "java.util.LinkedHashMap"
        | "java.util.Hashtable"
        | "java.util.Properties" => count(&header, 4, 8)?,
        _ => return Err(invalid("standard map serialized form")),
    };
    if values.len() != expected * 2 {
        return Err(invalid("map element count"));
    }
    Ok(values
        .chunks_exact(2)
        .map(|pair| (pair[0].clone(), pair[1].clone()))
        .collect())
}

fn json_map(value: &Value, remaining: &mut usize, depth: usize) -> Result<serde_json::Value> {
    let entries = entries(value)?;
    let all_strings = entries
        .iter()
        .all(|(key, _)| matches!(key.as_ref(), Value::Text(_)));
    if all_strings {
        let mut result = serde_json::Map::new();
        for (key, value) in entries {
            let Value::Text(key) = key.as_ref() else {
                return Err(invalid("map key type"));
            };
            if result
                .insert(key.clone(), value.json_bounded(remaining, depth + 1)?)
                .is_some()
            {
                return Err(invalid("duplicate JSON map key"));
            }
        }
        Ok(result.into())
    } else {
        let values = entries.iter().map(|(key, value)| Ok(serde_json::json!({"key": key.json_bounded(remaining, depth + 1)?, "value": value.json_bounded(remaining, depth + 1)?}))).collect::<Result<Vec<_>>>()?;
        Ok(serde_json::json!({"java_map_entries": values}))
    }
}

fn list(class: &str, fields: &Fields, annotations: &[Rc<Value>]) -> Result<Vec<Rc<Value>>> {
    match class {
        "java.util.Collections$EmptyList" | "java.util.Collections$EmptySet" => {
            return Ok(Vec::new());
        }
        "java.util.Collections$SingletonList" | "java.util.Collections$SingletonSet" => {
            return Ok(vec![
                fields
                    .get("element")
                    .ok_or_else(|| invalid("singleton element"))?
                    .clone(),
            ]);
        }
        "java.util.Arrays$ArrayList" => {
            if let Some(Value::Array(values)) = fields.get("a").map(Rc::as_ref) {
                return Ok(values.clone());
            }
            return Err(invalid("array-backed list"));
        }
        _ => {}
    }
    let (header, mut values) = pieces(annotations);
    let expected = match class {
        "java.util.ArrayList" | "java.util.LinkedList" => count(&header, 0, 4)?,
        "java.util.HashSet" | "java.util.LinkedHashSet" => count(&header, 8, 12)?,
        "java.util.TreeSet" => {
            if values.is_empty() {
                return Err(invalid("TreeSet comparator"));
            }
            values.remove(0);
            count(&header, 0, 4)?
        }
        _ => return Err(invalid("standard collection serialized form")),
    };
    if values.len() != expected {
        return Err(invalid("collection element count"));
    }
    Ok(values)
}

pub fn object_json(
    class: &str,
    fields: &Fields,
    annotations: &[Rc<Value>],
    remaining: &mut usize,
    depth: usize,
) -> Result<serde_json::Value> {
    match class {
        "javax.management.ObjectName" => {
            if let Some(value) = annotations
                .iter()
                .find(|value| matches!(value.as_ref(), Value::Text(_)))
            {
                return value.json_bounded(remaining, depth + 1);
            }
            return fields
                .get("canonicalName")
                .ok_or_else(|| invalid("ObjectName value"))?
                .json_bounded(remaining, depth + 1);
        }
        "javax.management.openmbean.CompositeDataSupport" => {
            let contents = fields
                .get("contents")
                .ok_or_else(|| invalid("CompositeData contents"))?;
            return json_map(contents, remaining, depth + 1);
        }
        "javax.management.openmbean.TabularDataSupport" => {
            let data = fields
                .get("dataMap")
                .ok_or_else(|| invalid("TabularData dataMap"))?;
            let rows = entries(data)?
                .iter()
                .map(|(_, value)| value.json_bounded(remaining, depth + 1))
                .collect::<Result<Vec<_>>>()?;
            return Ok(serde_json::json!({"java_tabular_rows": rows}));
        }
        "java.util.Date" => {
            let (bytes, _) = pieces(annotations);
            let millis = i64::from_be_bytes(
                bytes
                    .as_slice()
                    .try_into()
                    .map_err(|_| invalid("Date serialized time"))?,
            );
            return Ok(serde_json::json!({"java_date_epoch_ms": millis}));
        }
        "java.util.HashMap"
        | "java.util.LinkedHashMap"
        | "java.util.TreeMap"
        | "java.util.Hashtable"
        | "java.util.Properties"
        | "java.util.IdentityHashMap"
        | "java.util.Collections$EmptyMap"
        | "java.util.Collections$SingletonMap" => {
            return json_map(
                &Value::Object {
                    class: class.into(),
                    fields: fields.clone(),
                    annotations: annotations.to_vec(),
                },
                remaining,
                depth,
            );
        }
        "java.util.ArrayList"
        | "java.util.LinkedList"
        | "java.util.HashSet"
        | "java.util.LinkedHashSet"
        | "java.util.TreeSet"
        | "java.util.Arrays$ArrayList"
        | "java.util.Collections$EmptyList"
        | "java.util.Collections$EmptySet"
        | "java.util.Collections$SingletonList"
        | "java.util.Collections$SingletonSet" => {
            return json_array(&list(class, fields, annotations)?, remaining, depth);
        }
        _ => {}
    }
    if (class.starts_with("java.util.Collections$Unmodifiable")
        || class.starts_with("java.util.Collections$Synchronized"))
        && let Some(value) = fields
            .get("m")
            .or_else(|| fields.get("list"))
            .or_else(|| fields.get("c"))
    {
        return value.json_bounded(remaining, depth + 1);
    }
    // No class loading, readResolve, constructors or toString calls. Custom
    // serialized objects remain explicitly tagged wire fields, never invented
    // Java runtime objects or silently omitted attributes.
    let mut result = serde_json::Map::new();
    for (name, value) in fields {
        result.insert(name.clone(), value.json_bounded(remaining, depth + 1)?);
    }
    Ok(
        serde_json::json!({"java_class": class, "serialized_fields": result, "custom_data": json_array(annotations, remaining, depth)?}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collection_headers_and_elements_must_agree() {
        let map = |header, values: Vec<Rc<Value>>| {
            let mut annotations = vec![Rc::new(Value::Block(header))];
            annotations.extend(values);
            Value::Object {
                class: "java.util.HashMap".into(),
                fields: BTreeMap::new(),
                annotations,
            }
        };
        assert!(entries(&map(vec![0; 8], Vec::new())).unwrap().is_empty());
        for length in 0..8 {
            assert!(entries(&map(vec![0; length], Vec::new())).is_err());
        }
        assert!(entries(&map(vec![0, 0, 0, 16, 0, 0, 0, 1], Vec::new())).is_err());
        assert!(entries(&map(vec![0; 8], vec![Rc::new(Value::Null)])).is_err());
    }
}
