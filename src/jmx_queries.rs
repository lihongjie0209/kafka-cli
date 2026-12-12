//! Standard JMX name discovery and batched attributes, without Java execution.

use std::{collections::BTreeSet, time::Duration};

use crate::error::{Error, Result};

use super::{
    Remote, Row, invoke, object_name,
    serial::{self, Value},
    transport::Transport,
};

/// `ObjectName` wildcard detection, respecting quoted escape sequences.
pub fn is_pattern(name: &str) -> bool {
    let mut quoted = false;
    let mut escaped = false;
    for character in name.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        if quoted && character == '\\' {
            escaped = true;
            continue;
        }
        if character == '"' {
            quoted = !quoted;
            continue;
        }
        if matches!(character, '*' | '?') {
            return true;
        }
    }
    false
}

fn text(value: &Value) -> Result<&str> {
    match value {
        Value::Text(value) => Ok(value),
        _ => Err(serial::invalid("expected JMX string")),
    }
}

fn name(value: &Value) -> Result<String> {
    let Value::Object {
        class,
        annotations,
        fields,
    } = value
    else {
        return Err(serial::invalid("expected ObjectName"));
    };
    if class != "javax.management.ObjectName" {
        return Err(serial::invalid("queryNames element type"));
    }
    if let Some(value) = fields.get("canonicalName") {
        return Ok(text(value)?.into());
    }
    let values = annotations
        .iter()
        .filter_map(|value| {
            if let Value::Text(text) = value.as_ref() {
                Some(text)
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    if values.len() != 1 {
        return Err(serial::invalid("ObjectName serialized form"));
    }
    Ok(values[0].clone())
}

fn names(value: &Value) -> Result<BTreeSet<String>> {
    let Value::Object {
        class, annotations, ..
    } = value
    else {
        return Err(serial::invalid("queryNames result is not a set"));
    };
    if !matches!(
        class.as_str(),
        "java.util.HashSet" | "java.util.LinkedHashSet" | "java.util.TreeSet"
    ) {
        return Err(Error::Unsupported(format!(
            "nonstandard queryNames set serialization {class}"
        )));
    }
    let mut result = BTreeSet::new();
    let mut header = Vec::new();
    let mut elements = 0usize;
    for value in annotations {
        match value.as_ref() {
            Value::Block(bytes) => header.extend_from_slice(bytes),
            Value::Null => {}
            value => {
                result.insert(name(value)?);
                elements += 1;
            }
        }
    }
    let offset = if class == "java.util.TreeSet" { 0 } else { 8 };
    if header.len() != offset + 4 {
        return Err(serial::invalid("queryNames set header"));
    }
    let count = u32::from_be_bytes(
        header[offset..]
            .try_into()
            .map_err(|_| serial::invalid("queryNames count"))?,
    ) as usize;
    if count != elements {
        return Err(serial::invalid("queryNames element count"));
    }
    Ok(result)
}

pub fn discover(
    transport: &Transport,
    connection: &Remote,
    patterns: &[String],
    timeout: Duration,
) -> Result<BTreeSet<String>> {
    let mut result = BTreeSet::new();
    let queries = if patterns.is_empty() {
        vec![None]
    } else {
        patterns.iter().map(|name| Some(name.as_str())).collect()
    };
    for pattern in queries {
        let mut request = Vec::new();
        if let Some(pattern) = pattern {
            object_name(&mut request, pattern)?;
        } else {
            request.push(0x70);
        }
        request.extend_from_slice(&[0x70, 0x70]);
        let response = invoke(
            transport,
            connection,
            -1,
            9_152_567_528_369_059_802,
            &request,
            timeout,
            false,
        )?;
        result.extend(names(&response)?);
    }
    Ok(result)
}

fn attribute_list(object_name: &str, value: &Value, allowed: &[&str]) -> Result<Vec<Row>> {
    let Value::Object {
        class,
        annotations,
        fields,
    } = value
    else {
        return Err(serial::invalid("getAttributes result is not a list"));
    };
    if class != "javax.management.AttributeList" {
        return Err(serial::invalid("getAttributes result type"));
    }
    let mut rows = Vec::new();
    let size = match fields.get("size").map(std::rc::Rc::as_ref) {
        Some(Value::Scalar(value)) => value
            .as_u64()
            .ok_or_else(|| serial::invalid("AttributeList size"))?,
        _ => return Err(serial::invalid("AttributeList size field")),
    };
    let mut elements = 0u64;
    let mut header = Vec::new();
    for value in annotations {
        let Value::Object { class, fields, .. } = value.as_ref() else {
            if let Value::Block(bytes) = value.as_ref() {
                header.extend_from_slice(bytes);
                continue;
            }
            return Err(serial::invalid("AttributeList element type"));
        };
        if class != "javax.management.Attribute" {
            return Err(serial::invalid("AttributeList element class"));
        }
        elements += 1;
        let name = fields
            .get("name")
            .ok_or_else(|| serial::invalid("attribute name missing"))?;
        let name = text(name)?;
        if !allowed.contains(&name) {
            continue;
        }
        let value = fields
            .get("value")
            .ok_or_else(|| serial::invalid("attribute value missing"))?;
        rows.push(Row {
            object_name: object_name.into(),
            attribute: name.into(),
            value: value.json()?,
            error: None,
        });
    }
    if header.len() != 4
        || u64::from(u32::from_be_bytes(
            header
                .as_slice()
                .try_into()
                .map_err(|_| serial::invalid("AttributeList header"))?,
        )) != size
        || elements != size
    {
        return Err(serial::invalid("AttributeList element count"));
    }
    Ok(rows)
}

pub fn attributes(
    transport: &Transport,
    connection: &Remote,
    name: &str,
    attributes: &[&str],
    timeout: Duration,
) -> Result<Vec<Row>> {
    let mut request = Vec::new();
    object_name(&mut request, name)?;
    serial::string_array(&mut request, attributes)?;
    request.push(0x70);
    let response = invoke(
        transport,
        connection,
        -1,
        6_285_293_806_596_348_999,
        &request,
        timeout,
        false,
    )?;
    attribute_list(name, &response, attributes)
}

pub fn attribute_names(
    transport: &Transport,
    connection: &Remote,
    name: &str,
    timeout: Duration,
) -> Result<Vec<String>> {
    let mut request = Vec::new();
    object_name(&mut request, name)?;
    request.push(0x70);
    let response = invoke(
        transport,
        connection,
        -1,
        -7_404_813_916_326_233_354,
        &request,
        timeout,
        false,
    )?;
    let Value::Object { fields, .. } = response.as_ref() else {
        return Err(serial::invalid("MBeanInfo object"));
    };
    let Some(values) = fields.get("attributes") else {
        return Err(serial::invalid("MBeanInfo attributes field"));
    };
    let Value::Array(values) = values.as_ref() else {
        return Err(serial::invalid("MBeanInfo attributes array"));
    };
    let mut names = BTreeSet::new();
    for value in values {
        let Value::Object { fields, .. } = value.as_ref() else {
            return Err(serial::invalid("MBeanAttributeInfo object"));
        };
        let name = fields
            .get("name")
            .ok_or_else(|| serial::invalid("MBeanAttributeInfo name"))?;
        names.insert(text(name)?.to_owned());
    }
    Ok(names.into_iter().collect())
}

pub fn read_patterns(
    transport: &Transport,
    connection: &Remote,
    patterns: &[String],
    attributes: Option<&[String]>,
    timeout: Duration,
) -> Result<Vec<Row>> {
    let names = discover(transport, connection, patterns, timeout)?;
    if names.is_empty() {
        return Err(Error::Usage("No matched objects for the JMX query".into()));
    }
    let mut rows = Vec::new();
    for name in names {
        let selected = match attributes {
            Some(values) => values.to_vec(),
            None => attribute_names(transport, connection, &name, timeout)?,
        };
        let selected = selected.iter().map(String::as_str).collect::<Vec<_>>();
        rows.extend(self::attributes(
            transport, connection, &name, &selected, timeout,
        )?);
    }
    if rows.is_empty()
        && attributes.is_some()
        && (patterns.is_empty() || patterns.iter().any(|name| is_pattern(name)))
    {
        return Err(Error::Usage(
            "No matched attributes for the queried JMX objects".into(),
        ));
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcard_detection_respects_quoted_escapes() {
        assert!(is_pattern("fixture:type=*"));
        assert!(is_pattern("fixture?:type=Sample"));
        assert!(is_pattern(r#"fixture:type="sample?""#));
        assert!(!is_pattern(r#"fixture:type="sample\?""#));
        assert!(is_pattern(r#"fixture:type="sample\\?""#));
        assert!(!is_pattern("fixture:type=Sample"));
    }

    #[test]
    fn empty_batch_omission_is_distinct_from_missing_elements() {
        use std::{collections::BTreeMap, rc::Rc};
        let list = |size| Value::Object {
            class: "javax.management.AttributeList".into(),
            fields: BTreeMap::from([(
                "size".into(),
                Rc::new(Value::Scalar(serde_json::json!(size))),
            )]),
            annotations: vec![Rc::new(Value::Block(vec![0; 4]))],
        };
        assert!(
            attribute_list("fixture:type=Sample", &list(0), &["Missing"])
                .unwrap()
                .is_empty()
        );
        assert!(attribute_list("fixture:type=Sample", &list(1), &["Missing"]).is_err());
        let set = |count: u8| Value::Object {
            class: "java.util.HashSet".into(),
            fields: BTreeMap::new(),
            annotations: vec![Rc::new(Value::Block(vec![
                0, 0, 0, 16, 0x3f, 0x40, 0, 0, 0, 0, 0, count,
            ]))],
        };
        assert!(names(&set(0)).unwrap().is_empty());
        assert!(names(&set(1)).is_err());
    }
}
