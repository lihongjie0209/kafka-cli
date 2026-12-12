//! `MirrorMaker`'s three public record schemas; bounded independent Rust readers.
use super::{Formatter, record_error};
use crate::error::Result;

struct Reader<'a> {
    bytes: &'a [u8],
    position: usize,
    offset: i64,
}
impl Reader<'_> {
    fn fixed<const N: usize>(&mut self) -> Result<[u8; N]> {
        let end = self
            .position
            .checked_add(N)
            .ok_or_else(|| record_error(self.offset, "MirrorMaker record size overflow"))?;
        let bytes = self
            .bytes
            .get(self.position..end)
            .ok_or_else(|| record_error(self.offset, "truncated MirrorMaker record"))?;
        self.position = end;
        bytes
            .try_into()
            .map_err(|_| record_error(self.offset, "invalid fixed field"))
    }
    fn short(&mut self) -> Result<i16> {
        Ok(i16::from_be_bytes(self.fixed()?))
    }
    fn integer(&mut self) -> Result<i32> {
        Ok(i32::from_be_bytes(self.fixed()?))
    }
    fn long(&mut self) -> Result<i64> {
        Ok(i64::from_be_bytes(self.fixed()?))
    }
    fn string(&mut self) -> Result<String> {
        let count = usize::try_from(self.short()?)
            .map_err(|_| record_error(self.offset, "negative nonnullable string length"))?;
        let end = self
            .position
            .checked_add(count)
            .ok_or_else(|| record_error(self.offset, "MirrorMaker string size overflow"))?;
        let bytes = self
            .bytes
            .get(self.position..end)
            .ok_or_else(|| record_error(self.offset, "truncated MirrorMaker string"))?;
        self.position = end;
        Ok(crate::console_deserializer::java_utf8(bytes))
    }
    fn version_zero(&mut self) -> Result<()> {
        if self.short()? != 0 {
            return Err(record_error(
                self.offset,
                "unsupported MirrorMaker record version",
            ));
        }
        Ok(())
    }
}

pub fn record(
    kind: Formatter,
    key: Option<&[u8]>,
    value: Option<&[u8]>,
    offset: i64,
) -> Result<Vec<u8>> {
    let mut key = Reader {
        bytes: key.ok_or_else(|| record_error(offset, "MirrorMaker record missing key"))?,
        position: 0,
        offset,
    };
    let mut value = Reader {
        bytes: value.ok_or_else(|| record_error(offset, "MirrorMaker record missing value"))?,
        position: 0,
        offset,
    };
    let text = match kind {
        Formatter::Checkpoint => {
            let group = key.string()?;
            let topic = key.string()?;
            let partition = key.integer()?;
            value.version_zero()?;
            let upstream = value.long()?;
            let downstream = value.long()?;
            let metadata = value.string()?;
            format!(
                "Checkpoint{{consumerGroupId={group}, topicPartition={topic}-{partition}, upstreamOffset={upstream}, downstreamOffset={downstream}, metadata={metadata}}}\n"
            )
        }
        Formatter::Heartbeat => {
            let source = key.string()?;
            let target = key.string()?;
            value.version_zero()?;
            let timestamp = value.long()?;
            format!(
                "Heartbeat{{sourceClusterAlias={source}, targetClusterAlias={target}, timestamp={timestamp}}}\n"
            )
        }
        Formatter::OffsetSync => {
            let topic = key.string()?;
            let partition = key.integer()?;
            let upstream = value.long()?;
            let downstream = value.long()?;
            format!(
                "OffsetSync{{topicPartition={topic}-{partition}, upstreamOffset={upstream}, downstreamOffset={downstream}}}\n"
            )
        }
        _ => return Err(record_error(offset, "invalid MirrorMaker formatter")),
    };
    Ok(text.into_bytes())
}
