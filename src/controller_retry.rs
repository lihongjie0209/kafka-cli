//! Recognize leadership errors before returning an otherwise valid response.
use crate::error::Result;
use bytes::{Buf, Bytes};
use krafka::protocol::{self as p, ApiKey, VersionedDecode};

fn moved(code: krafka::error::ErrorCode) -> bool {
    matches!(code.to_i16(), 5 | 6 | 41 | 74 | 75)
}

pub fn controller_moved(key: ApiKey, version: i16, mut bytes: Bytes) -> Result<bool> {
    Ok(match key {
        ApiKey::DescribeConfigs => {
            p::DescribeConfigsResponse::decode_versioned(version, &mut bytes)?
                .results
                .iter()
                .any(|r| moved(r.error_code))
        }
        ApiKey::IncrementalAlterConfigs => {
            p::IncrementalAlterConfigsResponse::decode_versioned(version, &mut bytes)?
                .results
                .iter()
                .any(|r| moved(r.error_code))
        }
        ApiKey::UpdateFeatures => {
            let response = p::UpdateFeaturesResponse::decode_versioned(version, &mut bytes)?;
            moved(response.error_code) || response.results.iter().any(|r| moved(r.error_code))
        }
        ApiKey::AlterClientQuotas => {
            p::AlterClientQuotasResponse::decode_versioned(version, &mut bytes)?
                .entries
                .iter()
                .any(|r| moved(r.error_code))
        }
        ApiKey::AlterUserScramCredentials => {
            p::AlterUserScramCredentialsResponse::decode_v0(&mut bytes)?
                .results
                .iter()
                .any(|r| moved(r.error_code))
        }
        ApiKey::AlterPartitionReassignments => {
            let response = p::AlterPartitionReassignmentsResponse::decode_v0(&mut bytes)?;
            moved(response.error_code)
                || response
                    .responses
                    .iter()
                    .flat_map(|r| &r.partitions)
                    .any(|r| moved(r.error_code))
        }
        ApiKey::DescribeQuorum => crate::commands::quorum_controller_moved(bytes, version)?,
        ApiKey::UnregisterBroker
        | ApiKey::DescribeAcls
        | ApiKey::ListPartitionReassignments
        | ApiKey::Unknown(80 | 81) => {
            if bytes.remaining() < 6 {
                return Ok(false);
            }
            bytes.advance(4);
            moved(krafka::error::ErrorCode::from_i16(bytes.get_i16()))
        }
        ApiKey::CreateAcls | ApiKey::DeleteAcls => {
            if bytes.remaining() < 4 {
                return Ok(false);
            }
            bytes.advance(4);
            let count = if version >= 2 {
                crate::commands::decode_compact_len(&mut bytes)?
            } else {
                if bytes.remaining() < 4 {
                    return Ok(false);
                }
                usize::try_from(bytes.get_i32()).unwrap_or_default()
            };
            count > 0
                && bytes.remaining() >= 2
                && moved(krafka::error::ErrorCode::from_i16(bytes.get_i16()))
        }
        _ => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytes::BufMut;
    #[test]
    fn only_leadership_errors_retry() {
        for code in [0, 31, 41, 74] {
            let mut b = bytes::BytesMut::new();
            b.put_i32(0);
            b.put_i16(code);
            assert_eq!(
                controller_moved(ApiKey::UnregisterBroker, 0, b.freeze()).expect("response"),
                matches!(code, 41 | 74)
            );
        }
    }

    #[test]
    fn quorum_partition_leader_errors_are_retried_but_acl_errors_are_not() {
        for code in [6, 31] {
            let mut b = bytes::BytesMut::new();
            b.put_i16(0);
            b.put_u8(0);
            b.put_u8(2);
            b.put_u8(19);
            b.extend_from_slice(b"__cluster_metadata");
            b.put_u8(2);
            b.put_i32(0);
            b.put_i16(code);
            b.put_u8(0);
            let result = controller_moved(ApiKey::DescribeQuorum, 2, b.freeze());
            if code == 6 {
                assert!(result.expect("leadership error"));
            } else {
                assert!(result.is_err());
            }
        }
    }
}
