//! Data-only Java serialization decoding for JRMP replies; no class loading.

use std::{collections::BTreeMap, io::Read, rc::Rc};

use crate::error::{Error, Result};

#[path = "jmx_values.rs"]
mod values;

const LIMIT: usize = 8 * 1024 * 1024;

pub fn invalid(message: &str) -> Error {
    Error::Usage(format!("invalid JMX serialization: {message}"))
}

/// Java modified UTF-8, including null and supplementary UTF-16 pairs.
pub fn modified_utf(bytes: &[u8]) -> Result<String> {
    let mut units = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let first = bytes[at];
        at += 1;
        let unit = match first {
            1..=0x7f => u16::from(first),
            0xc0..=0xdf => {
                let next = *bytes.get(at).ok_or_else(|| invalid("truncated UTF"))?;
                at += 1;
                if next & 0xc0 != 0x80 {
                    return Err(invalid("UTF continuation"));
                }
                let value = (u16::from(first & 31) << 6) | u16::from(next & 63);
                if value < 128 && value != 0 {
                    return Err(invalid("overlong UTF"));
                }
                value
            }
            0xe0..=0xef => {
                let pair = bytes
                    .get(at..at + 2)
                    .ok_or_else(|| invalid("truncated UTF"))?;
                at += 2;
                if pair.iter().any(|value| value & 0xc0 != 0x80) {
                    return Err(invalid("UTF continuation"));
                }
                let value = (u16::from(first & 15) << 12)
                    | (u16::from(pair[0] & 63) << 6)
                    | u16::from(pair[1] & 63);
                if value < 2048 {
                    return Err(invalid("overlong UTF"));
                }
                value
            }
            _ => return Err(invalid("UTF leading byte")),
        };
        units.push(unit);
    }
    String::from_utf16(&units).map_err(|_| invalid("unpaired UTF surrogate"))
}

pub fn encode_utf(value: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    for unit in value.encode_utf16() {
        match unit {
            1..=0x7f => bytes.push(unit.to_be_bytes()[1]),
            0..=0x7ff => {
                bytes.push(0xc0 | (unit >> 6).to_be_bytes()[1]);
                bytes.push(0x80 | ((unit & 63) as u8));
            }
            _ => {
                bytes.push(0xe0 | ((unit >> 12) as u8));
                bytes.push(0x80 | (((unit >> 6) & 63) as u8));
                bytes.push(0x80 | ((unit & 63) as u8));
            }
        }
    }
    bytes
}

pub fn write_utf(output: &mut Vec<u8>, value: &str) -> Result<()> {
    let bytes = encode_utf(value);
    output.extend_from_slice(
        &u16::try_from(bytes.len())
            .map_err(|_| invalid("UTF length"))?
            .to_be_bytes(),
    );
    output.extend_from_slice(&bytes);
    Ok(())
}

pub fn string(output: &mut Vec<u8>, value: &str) -> Result<()> {
    let bytes = encode_utf(value);
    if bytes.len() > LIMIT {
        return Err(invalid("string exceeds 8 MiB"));
    }
    if let Ok(length) = u16::try_from(bytes.len()) {
        output.push(0x74);
        output.extend_from_slice(&length.to_be_bytes());
    } else {
        output.push(0x7c);
        output.extend_from_slice(&(bytes.len() as u64).to_be_bytes());
    }
    output.extend_from_slice(&bytes);
    Ok(())
}

pub fn string_array(output: &mut Vec<u8>, values: &[&str]) -> Result<()> {
    output.extend_from_slice(b"\x75\x72");
    write_utf(output, "[Ljava.lang.String;")?;
    output.extend_from_slice(&(-5_921_575_005_990_323_385i64).to_be_bytes());
    output.extend_from_slice(b"\x02\0\0\x70\x78\x70");
    output.extend_from_slice(
        &u32::try_from(values.len())
            .map_err(|_| invalid("string array length"))?
            .to_be_bytes(),
    );
    for value in values {
        string(output, value)?;
    }
    Ok(())
}

#[derive(Debug)]
pub enum Value {
    Null,
    CyclicReference,
    Text(String),
    Scalar(serde_json::Value),
    JavaClass(String),
    Enum {
        class: String,
        constant: String,
    },
    Block(Vec<u8>),
    Object {
        class: String,
        fields: BTreeMap<String, Rc<Self>>,
        annotations: Vec<Rc<Self>>,
    },
    Array(Vec<Rc<Self>>),
}

impl Value {
    pub fn class(&self) -> &str {
        if let Self::Object { class, .. } = self {
            class
        } else {
            "non-object"
        }
    }
    pub fn json(&self) -> Result<serde_json::Value> {
        self.json_bounded(&mut 100_000, 0)
    }
    fn json_bounded(&self, remaining: &mut usize, depth: usize) -> Result<serde_json::Value> {
        if *remaining == 0 || depth > 128 {
            return Err(invalid("expanded JSON graph limit"));
        }
        *remaining -= 1;
        match self {
            Self::Null => Ok(serde_json::Value::Null),
            Self::CyclicReference => Err(Error::Unsupported("cyclic JMX attribute graph".into())),
            Self::Text(value) => Ok(value.clone().into()),
            Self::Scalar(value) => Ok(value.clone()),
            Self::JavaClass(name) => Ok(serde_json::json!({"java_class": name})),
            Self::Enum { class, constant } => {
                Ok(serde_json::json!({"java_enum": class, "name": constant}))
            }
            Self::Array(values) => values
                .iter()
                .map(|value| value.json_bounded(remaining, depth + 1))
                .collect::<Result<Vec<_>>>()
                .map(Into::into),
            Self::Object { class, fields, .. }
                if matches!(
                    class.as_str(),
                    "java.lang.Long"
                        | "java.lang.Integer"
                        | "java.lang.Boolean"
                        | "java.lang.Double"
                        | "java.lang.Float"
                        | "java.lang.Short"
                        | "java.lang.Byte"
                        | "java.lang.Character"
                ) =>
            {
                fields
                    .get("value")
                    .ok_or_else(|| invalid("boxed value field"))?
                    .json_bounded(remaining, depth + 1)
            }
            Self::Object {
                class,
                fields,
                annotations,
            } => values::object_json(class, fields, annotations, remaining, depth),
            Self::Block(bytes) => {
                use base64::Engine;
                Ok(
                    serde_json::json!({"java_block_base64": base64::engine::general_purpose::STANDARD.encode(bytes)}),
                )
            }
        }
    }
    pub fn blocks(&self, output: &mut Vec<u8>) -> Result<()> {
        self.blocks_bounded(output, &mut 100_000, 0)
    }
    pub fn annotation_classes(&self) -> Result<Vec<String>> {
        let mut classes = Vec::new();
        self.annotation_classes_bounded(&mut classes, &mut 100_000, 0)?;
        Ok(classes)
    }
    fn annotation_classes_bounded(
        &self,
        classes: &mut Vec<String>,
        remaining: &mut usize,
        depth: usize,
    ) -> Result<()> {
        if *remaining == 0 || depth > 128 {
            return Err(invalid("factory graph limit"));
        }
        *remaining -= 1;
        if let Self::Object {
            fields,
            annotations,
            ..
        } = self
        {
            for value in fields.values() {
                value.annotation_classes_bounded(classes, remaining, depth + 1)?;
            }
            for value in annotations {
                if let Self::Object { class, .. } = value.as_ref() {
                    classes.push(class.clone());
                }
                value.annotation_classes_bounded(classes, remaining, depth + 1)?;
            }
        }
        Ok(())
    }
    fn blocks_bounded(
        &self,
        output: &mut Vec<u8>,
        remaining: &mut usize,
        depth: usize,
    ) -> Result<()> {
        if *remaining == 0 || depth > 128 || output.len() > LIMIT {
            return Err(invalid("expanded block graph limit"));
        }
        *remaining -= 1;
        match self {
            Self::Block(value) => output.extend_from_slice(value),
            Self::Object {
                fields,
                annotations,
                ..
            } => {
                for value in fields.values().chain(annotations) {
                    value.blocks_bounded(output, remaining, depth + 1)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}

#[derive(Clone)]
struct Descriptor {
    name: String,
    flags: u8,
    fields: Vec<(u8, String)>,
    parent: Option<Rc<Self>>,
}
enum Handle {
    Descriptor(Rc<Descriptor>),
    Value(Rc<Value>),
    Pending,
}

pub struct Decoder<R> {
    input: R,
    consumed: usize,
    handles: Vec<Handle>,
}

impl<R: Read> Decoder<R> {
    pub const fn new(input: R) -> Self {
        Self {
            input,
            consumed: 0,
            handles: Vec::new(),
        }
    }
    pub fn bytes(&mut self, length: usize) -> Result<Vec<u8>> {
        self.consumed = self
            .consumed
            .checked_add(length)
            .ok_or_else(|| invalid("length overflow"))?;
        if self.consumed > LIMIT {
            return Err(invalid("reply exceeds 8 MiB"));
        }
        let mut value = vec![0; length];
        self.input.read_exact(&mut value)?;
        Ok(value)
    }
    pub fn byte(&mut self) -> Result<u8> {
        Ok(self.bytes(1)?[0])
    }
    fn short(&mut self) -> Result<u16> {
        Ok(u16::from_be_bytes(
            self.bytes(2)?.try_into().map_err(|_| invalid("u16"))?,
        ))
    }
    fn int(&mut self) -> Result<u32> {
        Ok(u32::from_be_bytes(
            self.bytes(4)?.try_into().map_err(|_| invalid("u32"))?,
        ))
    }
    fn long(&mut self) -> Result<u64> {
        Ok(u64::from_be_bytes(
            self.bytes(8)?.try_into().map_err(|_| invalid("u64"))?,
        ))
    }
    fn utf(&mut self) -> Result<String> {
        let length = usize::from(self.short()?);
        modified_utf(&self.bytes(length)?)
    }
    fn reserve(&mut self) -> Result<usize> {
        if self.handles.len() >= 100_000 {
            return Err(invalid("handle limit"));
        }
        let index = self.handles.len();
        self.handles.push(Handle::Pending);
        Ok(index)
    }
    fn reference(&mut self) -> Result<usize> {
        let index = self
            .int()?
            .checked_sub(0x7e_0000)
            .ok_or_else(|| invalid("handle base"))? as usize;
        if index >= self.handles.len() {
            return Err(invalid("unknown handle"));
        }
        Ok(index)
    }
    fn descriptor(&mut self, depth: usize) -> Result<Option<Rc<Descriptor>>> {
        if depth > 128 {
            return Err(invalid("descriptor depth"));
        }
        let token = self.byte()?;
        match token {
            0x70 => Ok(None),
            0x71 => {
                let index = self.reference()?;
                match &self.handles[index] {
                    Handle::Descriptor(value) => Ok(Some(value.clone())),
                    _ => Err(invalid("descriptor reference")),
                }
            }
            0x72 => {
                let name = self.utf()?;
                self.long()?;
                let index = self.reserve()?;
                let flags = self.byte()?;
                let mut fields = Vec::new();
                for _ in 0..self.short()? {
                    let kind = self.byte()?;
                    let name = self.utf()?;
                    if matches!(kind, b'L' | b'[') {
                        self.value(depth + 1)?;
                    }
                    fields.push((kind, name));
                }
                self.annotations(depth + 1)?;
                let parent = self.descriptor(depth + 1)?;
                let descriptor = Rc::new(Descriptor {
                    name,
                    flags,
                    fields,
                    parent,
                });
                self.handles[index] = Handle::Descriptor(descriptor.clone());
                Ok(Some(descriptor))
            }
            0x7d => {
                let index = self.reserve()?;
                let count = self.int()?;
                if count > 1024 {
                    return Err(invalid("proxy interface count"));
                }
                for _ in 0..count {
                    self.utf()?;
                }
                self.annotations(depth + 1)?;
                let parent = self.descriptor(depth + 1)?;
                let descriptor = Rc::new(Descriptor {
                    name: "java.lang.reflect.Proxy".into(),
                    flags: 2,
                    fields: Vec::new(),
                    parent,
                });
                self.handles[index] = Handle::Descriptor(descriptor.clone());
                Ok(Some(descriptor))
            }
            _ => Err(invalid("descriptor token")),
        }
    }
    fn annotations(&mut self, depth: usize) -> Result<Vec<Rc<Value>>> {
        let mut values = Vec::new();
        loop {
            let token = self.byte()?;
            if token == 0x78 {
                return Ok(values);
            }
            values.push(self.token(token, depth + 1)?);
        }
    }
    fn primitive(&mut self, kind: u8) -> Result<Rc<Value>> {
        let value = match kind {
            b'Z' => serde_json::Value::Bool(self.byte()? != 0),
            b'B' => i8::from_be_bytes([self.byte()?]).into(),
            b'S' => {
                i16::from_be_bytes(self.bytes(2)?.try_into().map_err(|_| invalid("short"))?).into()
            }
            b'C' => char::from_u32(u32::from(self.short()?))
                .ok_or_else(|| invalid("surrogate character"))?
                .to_string()
                .into(),
            b'I' => {
                i32::from_be_bytes(self.bytes(4)?.try_into().map_err(|_| invalid("int"))?).into()
            }
            b'J' => {
                i64::from_be_bytes(self.bytes(8)?.try_into().map_err(|_| invalid("long"))?).into()
            }
            b'F' => {
                let value = f32::from_bits(self.int()?);
                serde_json::Number::from_f64(f64::from(value))
                    .map_or_else(|| value.to_string().into(), Into::into)
            }
            b'D' => {
                let value = f64::from_bits(self.long()?);
                serde_json::Number::from_f64(value)
                    .map_or_else(|| value.to_string().into(), Into::into)
            }
            _ => return Err(invalid("primitive kind")),
        };
        Ok(Rc::new(Value::Scalar(value)))
    }
    pub fn value(&mut self, depth: usize) -> Result<Rc<Value>> {
        let token = self.byte()?;
        self.token(token, depth)
    }
    fn token(&mut self, token: u8, depth: usize) -> Result<Rc<Value>> {
        if depth > 128 {
            return Err(invalid("object depth"));
        }
        match token {
            0x70 => Ok(Rc::new(Value::Null)),
            0x71 => {
                let index = self.reference()?;
                match &self.handles[index] {
                    Handle::Value(value) => Ok(value.clone()),
                    Handle::Pending => Ok(Rc::new(Value::CyclicReference)),
                    Handle::Descriptor(_) => Err(invalid("object reference")),
                }
            }
            0x74 | 0x7c => {
                let text = if token == 0x74 {
                    self.utf()?
                } else {
                    let length =
                        usize::try_from(self.long()?).map_err(|_| invalid("long string length"))?;
                    modified_utf(&self.bytes(length)?)?
                };
                let index = self.reserve()?;
                let value = Rc::new(Value::Text(text));
                self.handles[index] = Handle::Value(value.clone());
                Ok(value)
            }
            0x77 | 0x7a => {
                let length = if token == 0x77 {
                    usize::from(self.byte()?)
                } else {
                    self.int()? as usize
                };
                Ok(Rc::new(Value::Block(self.bytes(length)?)))
            }
            0x73 => {
                let descriptor = self
                    .descriptor(depth + 1)?
                    .ok_or_else(|| invalid("null object descriptor"))?;
                let index = self.reserve()?;
                let mut hierarchy = Vec::new();
                let mut current = Some(descriptor.clone());
                while let Some(value) = current.take() {
                    if hierarchy.len() > 128 {
                        return Err(invalid("class hierarchy"));
                    }
                    current.clone_from(&value.parent);
                    hierarchy.push(value);
                }
                let mut fields = BTreeMap::new();
                let mut annotations = Vec::new();
                for class in hierarchy.iter().rev() {
                    for (kind, name) in &class.fields {
                        let value = if matches!(*kind, b'L' | b'[') {
                            self.value(depth + 1)?
                        } else {
                            self.primitive(*kind)?
                        };
                        fields.insert(name.clone(), value);
                    }
                    if class.flags & 4 != 0 && class.flags & 8 == 0 {
                        return Err(Error::Unsupported("unframed class-specific Java readExternal cannot be decoded without its implementation".into()));
                    }
                    if class.flags & 1 != 0 || class.flags & 4 != 0 {
                        annotations.extend(self.annotations(depth + 1)?);
                    }
                }
                let value = Rc::new(Value::Object {
                    class: descriptor.name.clone(),
                    fields,
                    annotations,
                });
                self.handles[index] = Handle::Value(value.clone());
                Ok(value)
            }
            0x75 => self.array(depth),
            0x76 | 0x7e => self.class_value(token, depth),
            0x7b => {
                self.handles.clear();
                let exception = self.value(depth + 1)?;
                self.handles.clear();
                Err(Error::Usage(format!(
                    "JMX server serialization aborted: {}",
                    exception.class()
                )))
            }
            _ => Err(invalid("unsupported stream token")),
        }
    }
    fn class_value(&mut self, token: u8, depth: usize) -> Result<Rc<Value>> {
        let descriptor = self
            .descriptor(depth + 1)?
            .ok_or_else(|| invalid("Class/enum descriptor"))?;
        let index = self.reserve()?;
        let value = if token == 0x76 {
            Value::JavaClass(descriptor.name.clone())
        } else {
            let constant = self.value(depth + 1)?;
            let Value::Text(constant) = constant.as_ref() else {
                return Err(invalid("enum constant name"));
            };
            Value::Enum {
                class: descriptor.name.clone(),
                constant: constant.clone(),
            }
        };
        let value = Rc::new(value);
        self.handles[index] = Handle::Value(value.clone());
        Ok(value)
    }
    fn array(&mut self, depth: usize) -> Result<Rc<Value>> {
        let descriptor = self
            .descriptor(depth + 1)?
            .ok_or_else(|| invalid("array descriptor"))?;
        let index = self.reserve()?;
        let length = self.int()? as usize;
        if length > 100_000 {
            return Err(invalid("array length"));
        }
        let kind = *descriptor
            .name
            .as_bytes()
            .get(1)
            .ok_or_else(|| invalid("array type"))?;
        let mut values = Vec::new();
        for _ in 0..length {
            values.push(if matches!(kind, b'L' | b'[') {
                self.value(depth + 1)?
            } else {
                self.primitive(kind)?
            });
        }
        let value = Rc::new(Value::Array(values));
        self.handles[index] = Handle::Value(value.clone());
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modified_utf_roundtrip_and_invalid_inputs() {
        let text = "ASCII\0中文😀";
        assert_eq!(modified_utf(&encode_utf(text)).unwrap(), text);
        for invalid in [
            vec![0],
            vec![0xc0],
            vec![0xc1, 0x81],
            vec![0xed, 0xa0, 0x80],
            vec![0xf0, 0x90, 0x80, 0x80],
        ] {
            assert!(modified_utf(&invalid).is_err());
        }
    }

    #[test]
    fn strings_handles_and_truncations_are_checked() {
        let mut bytes = Vec::new();
        string(&mut bytes, "fixture").unwrap();
        for length in 0..bytes.len() {
            assert!(Decoder::new(&bytes[..length]).value(0).is_err());
        }
        assert_eq!(
            Decoder::new(&bytes[..]).value(0).unwrap().json().unwrap(),
            "fixture"
        );
        assert!(Decoder::new(&[0x71, 0, 0, 0, 0][..]).value(0).is_err());
        assert!(
            Decoder::new(&[0x7a, 0x7f, 0xff, 0xff, 0xff][..])
                .value(0)
                .is_err()
        );
    }

    #[test]
    fn long_strings_and_string_arrays_use_standard_serialization() {
        let long = "界".repeat(30_000);
        let mut bytes = Vec::new();
        string(&mut bytes, &long).unwrap();
        assert_eq!(bytes[0], 0x7c);
        assert_eq!(
            Decoder::new(bytes.as_slice())
                .value(0)
                .unwrap()
                .json()
                .unwrap(),
            long
        );
        let mut bytes = Vec::new();
        string_array(&mut bytes, &["Value", "\0😀"]).unwrap();
        assert_eq!(
            Decoder::new(bytes.as_slice())
                .value(0)
                .unwrap()
                .json()
                .unwrap(),
            serde_json::json!(["Value", "\0😀"])
        );
    }
}
