//! Offline Kafka record decoding using Apache Kafka's checked-in message schemas.
//! Schema source: apache/kafka 89ccd6a1260130e1a5ea83a0aa98a7d397482ace,
//! Apache License 2.0. See `tests/fixtures/APACHE-2.0.txt` and `NOTICE.offline`.

use crate::error::{Error, Result};
use serde_json::{Map, Value, json};
use std::sync::OnceLock;

fn schemas() -> Result<&'static Value> {
    static SCHEMAS: OnceLock<std::result::Result<Value, String>> = OnceLock::new();
    SCHEMAS
        .get_or_init(|| {
            serde_json::from_str(include_str!("offline_schemas.json")).map_err(|e| e.to_string())
        })
        .as_ref()
        .map_err(|e| invalid(e.clone()))
}

fn invalid(message: impl Into<String>) -> Error {
    Error::Config(message.into())
}

fn field_name(name: &str) -> String {
    let mut chars = name.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_lowercase().chain(chars).collect()
    })
}

struct Reader<'a> {
    data: &'a [u8],
    position: usize,
    java_strings: bool,
}
impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let end = self
            .position
            .checked_add(count)
            .ok_or_else(|| invalid("record length overflow"))?;
        let value = self
            .data
            .get(self.position..end)
            .ok_or_else(|| invalid("truncated coordinator/metadata record"))?;
        self.position = end;
        Ok(value)
    }
    fn integer(&mut self, count: usize) -> Result<i64> {
        let bytes = self.take(count)?;
        let mut value = if bytes[0] & 128 != 0 { -1_i64 } else { 0 };
        for byte in bytes {
            value = (value << 8) | i64::from(*byte);
        }
        Ok(value)
    }
    fn unsigned(&mut self) -> Result<u32> {
        let mut value = 0;
        for shift in (0..35).step_by(7) {
            let byte = self.take(1)?[0];
            if shift == 28 && byte > 15 {
                return Err(invalid("varint overflow"));
            }
            value |= u32::from(byte & 127) << shift;
            if byte & 128 == 0 {
                return Ok(value);
            }
        }
        Err(invalid("invalid unsigned varint"))
    }
    fn length(&mut self, flexible: bool, string: bool) -> Result<Option<usize>> {
        let length = if flexible {
            i64::from(self.unsigned()?) - 1
        } else {
            self.integer(if string { 2 } else { 4 })?
        };
        if length == -1 {
            return Ok(None);
        }
        let length = usize::try_from(length).map_err(|_| invalid("invalid negative length"))?;
        if length > self.data.len().saturating_sub(self.position) {
            return Err(invalid("record length exceeds remaining bytes"));
        }
        Ok(Some(length))
    }
}

fn matches_version(range: &str, version: i16) -> bool {
    if range == "none" || version < 0 {
        return false;
    }
    if let Some(start) = range.strip_suffix('+') {
        return start.parse::<i16>().is_ok_and(|v| version >= v);
    }
    if let Some((start, end)) = range.split_once('-') {
        return start.parse::<i16>().is_ok_and(|v| version >= v)
            && end.parse::<i16>().is_ok_and(|v| version <= v);
    }
    range.parse::<i16>() == Ok(version)
}

fn fields(
    reader: &mut Reader<'_>,
    schema: &Value,
    version: i16,
    flexible: bool,
    root: &Value,
    depth: usize,
) -> Result<Value> {
    if depth > 64 {
        return Err(invalid("record nesting exceeds 64"));
    }
    let definitions = schema["fields"]
        .as_array()
        .ok_or_else(|| invalid("missing schema fields"))?;
    let mut result = Map::new();
    for field in definitions {
        if !matches_version(
            field["versions"]
                .as_str()
                .or_else(|| field["taggedVersions"].as_str())
                .unwrap_or("0+"),
            version,
        ) {
            continue;
        }
        if matches_version(field["taggedVersions"].as_str().unwrap_or("none"), version) {
            continue;
        }
        let name = field["name"]
            .as_str()
            .ok_or_else(|| invalid("missing field name"))?;
        let value = field_value(
            reader,
            field,
            field["type"].as_str().unwrap_or(""),
            version,
            flexible,
            root,
            depth + 1,
        )?;
        result.insert(field_name(name), value);
    }
    if flexible {
        let count = reader.unsigned()?;
        if count as usize > reader.data.len().saturating_sub(reader.position) / 2 {
            return Err(invalid("truncated tagged fields"));
        }
        let mut previous = None;
        for _ in 0..count {
            let tag = reader.unsigned()?;
            if previous.is_some_and(|p| p >= tag) {
                return Err(invalid("unordered tagged fields"));
            }
            previous = Some(tag);
            let size = reader.unsigned()? as usize;
            let bytes = reader.take(size)?;
            if let Some(field) = definitions.iter().find(|f| {
                f["tag"].as_u64() == Some(u64::from(tag))
                    && matches_version(f["taggedVersions"].as_str().unwrap_or("none"), version)
            }) {
                let mut tagged = Reader {
                    data: bytes,
                    position: 0,
                    java_strings: reader.java_strings,
                };
                let value = field_value(
                    &mut tagged,
                    field,
                    field["type"].as_str().unwrap_or(""),
                    version,
                    flexible,
                    root,
                    depth + 1,
                )?;
                if tagged.position != bytes.len() {
                    return Err(invalid("trailing tagged field data"));
                }
                result.insert(field_name(field["name"].as_str().unwrap_or("")), value);
            }
        }
    }
    Ok(Value::Object(result))
}

fn read_float64(reader: &mut Reader<'_>) -> Result<Value> {
    let number = f64::from_be_bytes(reader.take(8)?.try_into().map_err(|_| invalid("float64"))?);
    Ok(if number.is_nan() {
        json!("NaN")
    } else if number == f64::INFINITY {
        json!("Infinity")
    } else if number == f64::NEG_INFINITY {
        json!("-Infinity")
    } else {
        json!(number)
    })
}

fn field_value(
    reader: &mut Reader<'_>,
    field: &Value,
    kind: &str,
    version: i16,
    flexible: bool,
    root: &Value,
    depth: usize,
) -> Result<Value> {
    if depth > 64 {
        return Err(invalid("record nesting exceeds 64"));
    }
    if let Some(element) = kind.strip_prefix("[]") {
        let Some(count) = reader.length(flexible, false)? else {
            if !matches_version(
                field["nullableVersions"].as_str().unwrap_or("none"),
                version,
            ) {
                return Err(invalid("null non-nullable array"));
            }
            return Ok(Value::Null);
        };
        let mut values = Vec::new();
        for _ in 0..count {
            values.push(field_value(
                reader,
                field,
                element,
                version,
                flexible,
                root,
                depth + 1,
            )?);
        }
        return Ok(Value::Array(values));
    }
    Ok(match kind {
        "int8" => json!(reader.integer(1)?),
        "int16" => json!(reader.integer(2)?),
        "int32" => json!(reader.integer(4)?),
        "int64" => json!(reader.integer(8)?),
        "float64" => read_float64(reader)?,
        "uint16" => json!(u16::from_be_bytes(
            reader.take(2)?.try_into().map_err(|_| invalid("uint16"))?
        )),
        "uint32" => json!(u32::from_be_bytes(
            reader.take(4)?.try_into().map_err(|_| invalid("uint32"))?
        )),
        "bool" => match reader.integer(1)? {
            0 => json!(false),
            1 => json!(true),
            _ => return Err(invalid("invalid boolean")),
        },
        "uuid" => {
            use base64::Engine;
            json!(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(reader.take(16)?))
        }
        "string" | "bytes" => {
            let Some(length) = reader.length(flexible, kind == "string")? else {
                if !matches_version(
                    field["nullableVersions"].as_str().unwrap_or("none"),
                    version,
                ) {
                    return Err(invalid("null non-nullable field"));
                }
                return Ok(Value::Null);
            };
            let bytes = reader.take(length)?;
            if kind == "string" {
                if reader.java_strings {
                    json!(crate::console_deserializer::java_utf8(bytes))
                } else {
                    json!(std::str::from_utf8(bytes).map_err(|_| invalid("invalid UTF-8"))?)
                }
            } else {
                use base64::Engine;
                json!(base64::engine::general_purpose::STANDARD.encode(bytes))
            }
        }
        _ => {
            // A nullable struct has an int8 presence marker. Nullable arrays
            // instead encode null in their length and do not mark each element.
            if field["type"] == kind
                && matches_version(
                    field["nullableVersions"].as_str().unwrap_or("none"),
                    version,
                )
                && reader.integer(1)? < 0
            {
                return Ok(Value::Null);
            }
            let common = root["commonStructs"]
                .as_array()
                .and_then(|s| s.iter().find(|s| s["name"] == kind));
            fields(
                reader,
                if field["fields"].is_array() {
                    field
                } else {
                    common.ok_or_else(|| invalid(format!("unsupported schema type {kind}")))?
                },
                version,
                flexible,
                root,
                depth + 1,
            )?
        }
    })
}

fn decode_body(reader: &mut Reader<'_>, schema: &Value, version: i16) -> Result<Value> {
    decode_body_policy(reader, schema, version, true)
}

fn decode_body_policy(
    reader: &mut Reader<'_>,
    schema: &Value,
    version: i16,
    require_end: bool,
) -> Result<Value> {
    if !matches_version(schema["validVersions"].as_str().unwrap_or("none"), version) {
        return Err(invalid(format!(
            "unsupported {} version {version}",
            schema["name"].as_str().unwrap_or("record")
        )));
    }
    let flexible = matches_version(
        schema["flexibleVersions"].as_str().unwrap_or("none"),
        version,
    );
    let value = fields(reader, schema, version, flexible, schema, 0)?;
    if require_end && reader.position != reader.data.len() {
        return Err(invalid("trailing bytes in coordinator/metadata record"));
    }
    Ok(json!({"type":schema["name"],"version":version,"data":value}))
}

pub fn known_coordinator_type(group: &str, kind: i16) -> Result<bool> {
    let schemas = schemas()?[group]
        .as_array()
        .ok_or_else(|| invalid("unknown decoder"))?;
    Ok(schemas.iter().any(|schema| {
        schema["apiKey"].as_i64() == Some(i64::from(kind)) && schema["type"] == "coordinator-key"
    }))
}

pub fn decode(group: &str, key: Option<&[u8]>, value: Option<&[u8]>) -> Result<Value> {
    decode_policy(group, key, value, true)
}

/// Console coordinator formatters follow the generated serde's trailing-byte policy.
/// Offline log/snapshot decoding keeps its original complete-record validation.
pub fn decode_console(group: &str, key: Option<&[u8]>, value: Option<&[u8]>) -> Result<Value> {
    decode_policy(group, key, value, false)
}

fn decode_policy(
    group: &str,
    key: Option<&[u8]>,
    value: Option<&[u8]>,
    require_end: bool,
) -> Result<Value> {
    let schemas = schemas()?[group]
        .as_array()
        .ok_or_else(|| invalid("unknown decoder"))?;
    if group == "cluster" || group == "remote" {
        let Some(value) = value else {
            return Ok(Value::Null);
        };
        let mut reader = Reader {
            data: value,
            position: 0,
            java_strings: !require_end,
        };
        if reader.unsigned()? != 1 {
            return Err(invalid("unsupported metadata frame version"));
        }
        let kind = reader.unsigned()?;
        let version =
            i16::try_from(reader.unsigned()?).map_err(|_| invalid("invalid metadata version"))?;
        let schema = schemas
            .iter()
            .find(|s| s["apiKey"].as_u64() == Some(u64::from(kind)))
            .ok_or_else(|| invalid(format!("unknown {group} record type {kind}")))?;
        // RemoteLogMetadataSerde validates the complete framed message even for
        // console output; coordinator serdes permit trailing bytes instead.
        return decode_body_policy(
            &mut reader,
            schema,
            version,
            require_end || group == "remote",
        );
    }
    let mut reader = Reader {
        data: key.ok_or_else(|| invalid("coordinator record requires key"))?,
        position: 0,
        java_strings: !require_end,
    };
    let kind = reader.integer(2)?;
    let key_schema = schemas
        .iter()
        .find(|s| s["apiKey"].as_i64() == Some(kind) && s["type"] == "coordinator-key")
        .ok_or_else(|| invalid(format!("unknown {group} key version/type {kind}")))?;
    let key = decode_body_policy(&mut reader, key_schema, 0, require_end)?;
    let value = if let Some(value) = value {
        let schema = schemas
            .iter()
            .find(|s| s["apiKey"].as_i64() == Some(kind) && s["type"] == "coordinator-value")
            .ok_or_else(|| invalid("missing coordinator value schema"))?;
        let mut reader = Reader {
            data: value,
            position: 0,
            java_strings: !require_end,
        };
        let version =
            i16::try_from(reader.integer(2)?).map_err(|_| invalid("value version overflow"))?;
        decode_body_policy(&mut reader, schema, version, require_end)?
    } else {
        Value::Null
    };
    Ok(json!({"key":key,"value":value}))
}

pub(super) fn validate_control_version(key: Option<&[u8]>, value: Option<&[u8]>) -> Result<()> {
    let key = key.ok_or_else(|| invalid("control record missing key"))?;
    if key.len() != 4 || key[..2] != [0, 0] {
        return Err(invalid("unsupported control key version or length"));
    }
    let kind = i16::from_be_bytes([key[2], key[3]]);
    if !(0..=6).contains(&kind) {
        return Err(invalid(format!("unknown control record type {kind}")));
    }
    let value = value.ok_or_else(|| invalid("control record missing value"))?;
    if value.len() < 2 {
        return Err(invalid("unsupported control value version"));
    }
    let version = i16::from_be_bytes([value[0], value[1]]);
    let supported = if kind == 0 || kind == 1 {
        version == 0
    } else {
        schemas()?["control"]
            .as_array()
            .and_then(|s| {
                s.iter()
                    .find(|s| s["apiKey"].as_i64() == Some(i64::from(kind)))
            })
            .is_some_and(|s| {
                matches_version(s["validVersions"].as_str().unwrap_or("none"), version)
            })
    };
    if !supported {
        return Err(invalid(format!(
            "unsupported control value version {version}"
        )));
    }
    Ok(())
}

pub fn validate_control(key: Option<&[u8]>, value: Option<&[u8]>) -> Result<Value> {
    validate_control_version(key, value)?;
    let key = key.ok_or_else(|| invalid("control record missing key"))?;
    let value = value.ok_or_else(|| invalid("control record missing value"))?;
    let kind = i16::from_be_bytes([key[2], key[3]]);
    if kind == 0 || kind == 1 {
        if value.len() != 6 {
            return Err(invalid("invalid end transaction marker length"));
        }
        return Ok(Value::Null);
    }
    let schema = schemas()?["control"]
        .as_array()
        .and_then(|schemas| {
            schemas
                .iter()
                .find(|s| s["apiKey"].as_i64() == Some(i64::from(kind)))
        })
        .ok_or_else(|| invalid(format!("unknown control record type {kind}")))?;
    let mut reader = Reader {
        data: value,
        position: 0,
        java_strings: false,
    };
    decode_body(
        &mut reader,
        schema,
        i16::from_be_bytes([value[0], value[1]]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_lengths_and_versions_are_bounded_and_rejected() {
        for bytes in [
            vec![0xff; 16],
            vec![1, 12, 0, 0xff, 0xff, 0xff, 0xff, 15],
            vec![1, 12, 99],
            vec![0, 12, 0],
            vec![1, 127, 0],
        ] {
            assert!(decode("cluster", None, Some(&bytes)).is_err());
        }
        let huge = [0x7f, 0xff, 0xff, 0xff];
        let mut reader = Reader {
            data: &huge,
            position: 0,
            java_strings: false,
        };
        assert!(reader.length(false, false).is_err());
    }

    #[test]
    fn truncated_records_never_panic() {
        let valid = [
            1, 12, 0, 17, b'm', b'e', b't', b'a', b'd', b'a', b't', b'a', b'.', b'v', b'e', b'r',
            b's', b'i', b'o', b'n', 0, 25, 0,
        ];
        for end in 0..valid.len() {
            assert!(decode("cluster", None, Some(&valid[..end])).is_err());
        }
        assert_eq!(
            decode("cluster", None, Some(&valid)).unwrap()["data"]["featureLevel"],
            25
        );
    }
}
