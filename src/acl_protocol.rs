//! ACL v1/v2/v3 codecs pinned to Kafka 89ccd6a1260130e1a5ea83a0aa98a7d397482ace.
//! The v3 USER resource is gated on each server's advertised API range.
use super::*;
use crate::controller::Session;

pub(super) fn requires_protocol(action: &AclAction) -> bool {
    let (filter, operations) = match action {
        AclAction::List(f) => (f, &[][..]),
        AclAction::Add(m) | AclAction::Remove(m) => (&m.filter, m.operation.as_slice()),
    };
    !filter.delegation_token.is_empty()
        || !filter.user_principal.is_empty()
        || operations.iter().any(|s| {
            matches!(
                s.to_ascii_lowercase().replace(['-', '_'], "").as_str(),
                "twophasecommit" | "createtokens" | "describetokens"
            )
        })
}

const fn resource_code(r: AclResourceType) -> i8 {
    match r {
        AclResourceType::Any => 1,
        AclResourceType::Topic => 2,
        AclResourceType::Group => 3,
        AclResourceType::Cluster => 4,
        AclResourceType::TransactionalId => 5,
        AclResourceType::DelegationToken => 6,
        AclResourceType::User => 7,
    }
}
const fn operation_code(o: AclOperation) -> i8 {
    match o {
        AclOperation::Any => 1,
        AclOperation::All => 2,
        AclOperation::Read => 3,
        AclOperation::Write => 4,
        AclOperation::Create => 5,
        AclOperation::Delete => 6,
        AclOperation::Alter => 7,
        AclOperation::Describe => 8,
        AclOperation::ClusterAction => 9,
        AclOperation::DescribeConfigs => 10,
        AclOperation::AlterConfigs => 11,
        AclOperation::IdempotentWrite => 12,
        AclOperation::CreateTokens => 13,
        AclOperation::DescribeTokens => 14,
        AclOperation::TwoPhaseCommit => 15,
    }
}
const fn pattern_code(p: AclPatternType) -> i8 {
    match p {
        AclPatternType::Any => 1,
        AclPatternType::Match => 2,
        AclPatternType::Literal => 3,
        AclPatternType::Prefixed => 4,
    }
}
const fn permission_code(p: AclPermissionType) -> i8 {
    match p {
        AclPermissionType::Any => 1,
        AclPermissionType::Deny => 2,
        AclPermissionType::Allow => 3,
    }
}

fn resource(code: i8) -> Result<AclResourceType> {
    Ok(match code {
        1 => AclResourceType::Any,
        2 => AclResourceType::Topic,
        3 => AclResourceType::Group,
        4 => AclResourceType::Cluster,
        5 => AclResourceType::TransactionalId,
        6 => AclResourceType::DelegationToken,
        7 => AclResourceType::User,
        _ => {
            return Err(Error::Unsupported(format!(
                "unknown ACL resource code {code}"
            )));
        }
    })
}
fn operation(code: i8) -> Result<AclOperation> {
    Ok(match code {
        1 => AclOperation::Any,
        2 => AclOperation::All,
        3 => AclOperation::Read,
        4 => AclOperation::Write,
        5 => AclOperation::Create,
        6 => AclOperation::Delete,
        7 => AclOperation::Alter,
        8 => AclOperation::Describe,
        9 => AclOperation::ClusterAction,
        10 => AclOperation::DescribeConfigs,
        11 => AclOperation::AlterConfigs,
        12 => AclOperation::IdempotentWrite,
        13 => AclOperation::CreateTokens,
        14 => AclOperation::DescribeTokens,
        15 => AclOperation::TwoPhaseCommit,
        _ => {
            return Err(Error::Unsupported(format!(
                "unknown ACL operation code {code}"
            )));
        }
    })
}
fn pattern(code: i8) -> Result<AclPatternType> {
    match code {
        1 => Ok(AclPatternType::Any),
        2 => Ok(AclPatternType::Match),
        3 => Ok(AclPatternType::Literal),
        4 => Ok(AclPatternType::Prefixed),
        _ => Err(Error::Unsupported(format!(
            "unknown ACL pattern code {code}"
        ))),
    }
}
fn permission(code: i8) -> Result<AclPermissionType> {
    match code {
        1 => Ok(AclPermissionType::Any),
        2 => Ok(AclPermissionType::Deny),
        3 => Ok(AclPermissionType::Allow),
        _ => Err(Error::Unsupported(format!(
            "unknown ACL permission code {code}"
        ))),
    }
}

fn len(b: &mut BytesMut, n: usize, v: i16) -> krafka::error::Result<()> {
    if v >= 2 {
        encode_unsigned_varint(n + 1, b);
    } else {
        b.put_i32(i32::try_from(n).map_err(|_| krafka::KrafkaError::config("too many ACLs"))?);
    }
    Ok(())
}
fn string(b: &mut BytesMut, s: Option<&str>, v: i16) -> krafka::error::Result<()> {
    if v >= 2 {
        encode_nullable_compact_string(s, b);
        Ok(())
    } else {
        KafkaString(s.map(str::to_owned)).try_encode(b)
    }
}
fn tags(b: &mut BytesMut, v: i16) {
    if v >= 2 {
        b.put_u8(0);
    }
}
fn encode_filter(b: &mut BytesMut, f: &AclBindingFilter, v: i16) -> krafka::error::Result<()> {
    b.put_i8(resource_code(f.resource_type));
    string(b, f.resource_name.as_deref(), v)?;
    b.put_i8(pattern_code(f.pattern_type));
    string(b, f.principal.as_deref(), v)?;
    string(b, f.host.as_deref(), v)?;
    b.put_i8(operation_code(f.operation));
    b.put_i8(permission_code(f.permission_type));
    tags(b, v);
    Ok(())
}
fn encode_binding(b: &mut BytesMut, f: &AclBinding, v: i16) -> krafka::error::Result<()> {
    b.put_i8(resource_code(f.resource_type));
    string(b, Some(&f.resource_name), v)?;
    b.put_i8(pattern_code(f.pattern_type));
    string(b, Some(&f.principal), v)?;
    string(b, Some(&f.host), v)?;
    b.put_i8(operation_code(f.operation));
    b.put_i8(permission_code(f.permission_type));
    tags(b, v);
    Ok(())
}

struct Reader {
    b: bytes::Bytes,
    v: i16,
}
impl Reader {
    fn need(&self, n: usize) -> Result<()> {
        if self.b.remaining() < n {
            Err(Error::Config("truncated ACL response".into()))
        } else {
            Ok(())
        }
    }
    fn byte(&mut self) -> Result<i8> {
        self.need(1)?;
        Ok(self.b.get_i8())
    }
    fn short(&mut self) -> Result<i16> {
        self.need(2)?;
        Ok(self.b.get_i16())
    }
    fn int(&mut self) -> Result<i32> {
        self.need(4)?;
        Ok(self.b.get_i32())
    }
    fn len(&mut self) -> Result<usize> {
        if self.v >= 2 {
            decode_compact_len(&mut self.b)
        } else {
            usize::try_from(self.int()?)
                .map_err(|_| Error::Config("invalid ACL array length".into()))
        }
    }
    fn string(&mut self) -> Result<Option<String>> {
        if self.v >= 2 {
            return decode_nullable_compact_string(&mut self.b);
        }
        let n = self.short()?;
        if n == -1 {
            return Ok(None);
        }
        let n =
            usize::try_from(n).map_err(|_| Error::Config("invalid ACL string length".into()))?;
        self.need(n)?;
        String::from_utf8(self.b.copy_to_bytes(n).to_vec())
            .map(Some)
            .map_err(|_| Error::Config("invalid UTF-8 in ACL response".into()))
    }
    fn required(&mut self) -> Result<String> {
        self.string()?
            .ok_or_else(|| Error::Config("null required ACL string".into()))
    }
    fn tags(&mut self) -> Result<()> {
        if self.v >= 2 {
            skip_tagged_fields(&mut self.b)?;
        }
        Ok(())
    }
    fn error(&mut self) -> Result<Option<String>> {
        let code = self.short()?;
        let message = self.string()?;
        Ok((code != 0).then(|| {
            format!(
                "Kafka ACL error {code}: {}",
                message
                    .unwrap_or_else(|| format!("{:?}", krafka::error::ErrorCode::from_i16(code)))
            )
        }))
    }
    fn entry(&mut self, r: AclResourceType, name: &str, p: AclPatternType) -> Result<AclBinding> {
        let principal = self.required()?;
        let host = self.required()?;
        let operation = operation(self.byte()?)?;
        let permission_type = permission(self.byte()?)?;
        self.tags()?;
        Ok(AclBinding {
            resource_type: r,
            resource_name: name.into(),
            pattern_type: p,
            principal,
            host,
            operation,
            permission_type,
        })
    }
    fn finish(&mut self) -> Result<()> {
        self.tags()?;
        if self.b.has_remaining() {
            return Err(Error::Config("trailing ACL response bytes".into()));
        }
        Ok(())
    }
}

fn decode_describe(bytes: bytes::Bytes, v: i16) -> Result<Vec<AclBinding>> {
    let mut r = Reader { b: bytes, v };
    r.int()?;
    if let Some(error) = r.error()? {
        return Err(Error::Config(error));
    }
    let mut rows = Vec::new();
    for _ in 0..r.len()? {
        let kind = resource(r.byte()?)?;
        let name = r.required()?;
        let p = pattern(r.byte()?)?;
        for _ in 0..r.len()? {
            rows.push(r.entry(kind, &name, p)?);
        }
        r.tags()?;
    }
    r.finish()?;
    Ok(rows)
}

async fn describe(session: &Session, f: &AclBindingFilter) -> Result<Vec<AclBinding>> {
    let min = if f.resource_type == AclResourceType::User {
        3
    } else {
        1
    };
    let (v, bytes) = session
        .request(ApiKey::DescribeAcls, 3, min, |b, v| encode_filter(b, f, v))
        .await?;
    decode_describe(bytes, v)
}

fn decode_delete(
    bytes: bytes::Bytes,
    v: i16,
    expected_filters: usize,
) -> Result<ffi::AclMutationResult> {
    let mut r = Reader { b: bytes, v };
    r.int()?;
    let count = r.len()?;
    if count != expected_filters {
        return Err(Error::Config(
            "DeleteAcls result count differs from request".into(),
        ));
    }
    let mut result = ffi::AclMutationResult {
        matched: 0,
        failures: 0,
        errors: Vec::new(),
    };
    for _ in 0..count {
        if let Some(error) = r.error()? {
            result.failures += 1;
            result.errors.push(error);
        }
        for _ in 0..r.len()? {
            let error = r.error()?;
            let kind = resource(r.byte()?)?;
            let name = r.required()?;
            let p = pattern(r.byte()?)?;
            r.entry(kind, &name, p)?;
            if let Some(error) = error {
                result.failures += 1;
                result.errors.push(error);
            } else {
                result.matched += 1;
            }
        }
        r.tags()?;
    }
    r.finish()?;
    Ok(result)
}

fn filters(filter: &crate::cli::AclFilterArgs) -> Result<Vec<AclBindingFilter>> {
    let resources = acl_resources(filter)?;
    let resources = if resources.is_empty() {
        vec![(AclResourceType::Any, None)]
    } else {
        resources.into_iter().map(|(t, n)| (t, Some(n))).collect()
    };
    Ok(resources
        .into_iter()
        .map(|(resource_type, resource_name)| AclBindingFilter {
            resource_type,
            resource_name,
            pattern_type: acl_wire_pattern(filter.resource_pattern_type),
            principal: None,
            host: None,
            operation: AclOperation::Any,
            permission_type: AclPermissionType::Any,
        })
        .collect())
}

#[expect(
    clippy::too_many_lines,
    reason = "ACL describe/create/delete have distinct result and preview contracts"
)]
pub(super) async fn execute(
    session: &Session,
    format: OutputFormat,
    action: &AclAction,
) -> Result<()> {
    match action {
        AclAction::List(filter) => {
            let principals = normalized_acl_values(&filter.principal, "principal")?;
            let mut rows = HashSet::new();
            for f in filters(filter)? {
                rows.extend(
                    describe(session, &f)
                        .await?
                        .into_iter()
                        .filter(|b| principals.is_empty() || principals.contains(&b.principal)),
                );
            }
            write_rows(format, "acls.list", rows.into_iter().collect())
        }
        AclAction::Add(mutation) => {
            let ops = if mutation.operation.is_empty() && !mutation.producer && !mutation.consumer {
                vec![AclOperation::All]
            } else {
                acl_operations(&mutation.operation)?
            };
            let bindings = acl_bindings(mutation, &ops)?;
            if !mutation.execute {
                return write_rows(format, "acls.add.preview", bindings);
            }
            let mut existing = HashSet::new();
            let mut resources = HashSet::new();
            for b in &bindings {
                if resources.insert((b.resource_type, b.resource_name.clone(), b.pattern_type)) {
                    existing.extend(
                        describe(
                            session,
                            &AclBindingFilter {
                                resource_type: b.resource_type,
                                resource_name: Some(b.resource_name.clone()),
                                pattern_type: b.pattern_type,
                                principal: None,
                                host: None,
                                operation: AclOperation::Any,
                                permission_type: AclPermissionType::Any,
                            },
                        )
                        .await?,
                    );
                }
            }
            let (missing, already) = filter_missing_acl_bindings(bindings, &existing);
            let mut result = ffi::AclMutationResult {
                matched: 0,
                failures: 0,
                errors: Vec::new(),
            };
            if !missing.is_empty() {
                let min = if missing
                    .iter()
                    .any(|b| b.resource_type == AclResourceType::User)
                {
                    3
                } else {
                    1
                };
                let (v, bytes) = session
                    .request(ApiKey::CreateAcls, 3, min, |b, v| {
                        len(b, missing.len(), v)?;
                        for row in &missing {
                            encode_binding(b, row, v)?;
                        }
                        tags(b, v);
                        Ok(())
                    })
                    .await?;
                let mut r = Reader { b: bytes, v };
                r.int()?;
                let count = r.len()?;
                if count != missing.len() {
                    return Err(Error::Config(
                        "CreateAcls result count differs from request".into(),
                    ));
                }
                result.matched = count;
                for _ in 0..count {
                    if let Some(error) = r.error()? {
                        result.failures += 1;
                        result.errors.push(error);
                    }
                    r.tags()?;
                }
                r.finish()?;
            }
            write_acl_mutation_result(
                format,
                "acls.add",
                &format!(
                    "CREATED {}; ALREADY_EXISTS {already}",
                    result.matched.saturating_sub(result.failures)
                ),
                &result,
            )?;
            check_result(&result, missing.len())
        }
        AclAction::Remove(mutation) => {
            let filters = acl_removal_filters(mutation, &acl_operations(&mutation.operation)?)?;
            if !mutation.execute {
                let mut rows = HashSet::new();
                for f in &filters {
                    rows.extend(describe(session, f).await?);
                }
                return write_rows(format, "acls.remove.preview", rows.into_iter().collect());
            }
            // Native empty results can mean authorization refusal. Verify the
            // exact same filters with the same session before any DeleteAcls.
            for filter in &filters {
                describe(session, filter).await?;
            }
            let min = if filters
                .iter()
                .any(|f| f.resource_type == AclResourceType::User)
            {
                3
            } else {
                1
            };
            let (v, bytes) = session
                .request(ApiKey::DeleteAcls, 3, min, |b, v| {
                    len(b, filters.len(), v)?;
                    for f in &filters {
                        encode_filter(b, f, v)?;
                    }
                    tags(b, v);
                    Ok(())
                })
                .await?;
            let result = decode_delete(bytes, v, filters.len())?;
            write_acl_mutation_result(
                format,
                "acls.remove",
                &format!("DELETED {}", result.matched),
                &result,
            )?;
            // A filter can match multiple bindings, each with its own error.
            // Report result units rather than an impossible failed>total count.
            check_result(&result, result.matched + result.failures)
        }
    }
}

const fn check_result(result: &ffi::AclMutationResult, total: usize) -> Result<()> {
    if result.failures == 0 {
        Ok(())
    } else {
        Err(Error::Partial {
            failed: result.failures,
            total,
        })
    }
}
fn write_rows(format: OutputFormat, command: &str, bindings: Vec<AclBinding>) -> Result<()> {
    let mut rows = bindings.into_iter().map(acl_row).collect::<Vec<_>>();
    rows.sort_by_key(|r| {
        (
            r.resource_type.clone(),
            r.resource_name.clone(),
            r.pattern_type.clone(),
            r.principal.clone(),
            r.host.clone(),
            r.operation.clone(),
            r.permission.clone(),
        )
    });
    output::write_value(format, command, &rows, |rows| acl_table(rows))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn deletion_batch(v: i16) -> bytes::Bytes {
        let mut b = BytesMut::new();
        b.put_i32(0);
        len(&mut b, 2, v).expect("filters");
        b.put_i16(31);
        string(&mut b, Some("filter denied"), v).expect("message");
        len(&mut b, 0, v).expect("empty");
        tags(&mut b, v);
        b.put_i16(0);
        string(&mut b, None, v).expect("message");
        len(&mut b, 2, v).expect("matches");
        for code in [0, 31] {
            b.put_i16(code);
            string(&mut b, (code != 0).then_some("binding denied"), v).expect("message");
            encode_binding(
                &mut b,
                &AclBinding {
                    resource_type: AclResourceType::User,
                    resource_name: "User:owner".into(),
                    pattern_type: AclPatternType::Literal,
                    principal: "User:bob".into(),
                    host: "*".into(),
                    operation: AclOperation::DescribeTokens,
                    permission_type: AclPermissionType::Allow,
                },
                v,
            )
            .expect("binding");
        }
        tags(&mut b, v);
        tags(&mut b, v);
        b.freeze()
    }

    #[test]
    fn delete_batch_preserves_filter_and_binding_errors_and_counts_results() {
        for v in [1, 2, 3] {
            let bytes = deletion_batch(v);
            for n in 0..bytes.len() {
                assert!(
                    decode_delete(bytes.slice(..n), v, 2).is_err(),
                    "v{v} truncated {n}"
                );
            }
            assert!(decode_delete(bytes.clone(), v, 1).is_err());
            let result = decode_delete(bytes, v, 2).expect("mixed batch");
            assert_eq!((result.matched, result.failures), (1, 2));
            assert!(result.errors[0].contains("filter denied"));
            assert!(result.errors[1].contains("binding denied"));
            assert!(matches!(
                check_result(&result, result.matched + result.failures),
                Err(Error::Partial {
                    failed: 2,
                    total: 3
                })
            ));
        }
    }

    #[test]
    fn describe_errors_and_unknown_enums_never_become_successful_empty_results() {
        for v in [1, 2, 3] {
            let mut denied = BytesMut::new();
            denied.put_i32(0);
            denied.put_i16(31);
            string(&mut denied, Some("describe denied"), v).expect("message");
            len(&mut denied, 0, v).expect("empty");
            tags(&mut denied, v);
            assert!(
                decode_describe(denied.freeze(), v)
                    .expect_err("authorization failure")
                    .to_string()
                    .contains("describe denied")
            );
            for unknown in 0..4 {
                let mut b = BytesMut::new();
                b.put_i32(0);
                b.put_i16(0);
                string(&mut b, None, v).expect("message");
                len(&mut b, 1, v).expect("resources");
                b.put_i8(if unknown == 0 { 127 } else { 7 });
                string(&mut b, Some("User:owner"), v).expect("name");
                b.put_i8(if unknown == 1 { 127 } else { 3 });
                len(&mut b, 1, v).expect("bindings");
                string(&mut b, Some("User:bob"), v).expect("principal");
                string(&mut b, Some("*"), v).expect("host");
                b.put_i8(if unknown == 2 { 127 } else { 14 });
                b.put_i8(if unknown == 3 { 127 } else { 3 });
                tags(&mut b, v);
                tags(&mut b, v);
                tags(&mut b, v);
                assert!(
                    matches!(decode_describe(b.freeze(), v), Err(Error::Unsupported(_))),
                    "v{v} field {unknown}"
                );
            }
        }
    }
    #[tokio::test]
    async fn user_resource_requires_server_advertised_v3_before_sending_acl() {
        use std::io::{Read, Write};
        for (minimum, maximum) in [(1, 2), (4, 4)] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listener");
            let address = listener.local_addr().expect("address").to_string();
            let server = std::thread::spawn(move || {
                let (mut socket, _) = listener.accept().expect("accept");
                socket
                    .set_read_timeout(Some(Duration::from_millis(500)))
                    .expect("timeout");
                let mut size = [0; 4];
                socket.read_exact(&mut size).expect("size");
                let mut request =
                    vec![0; usize::try_from(i32::from_be_bytes(size)).expect("length")];
                socket.read_exact(&mut request).expect("ApiVersions");
                assert_eq!(&request[..2], &18_i16.to_be_bytes());
                let mut response = BytesMut::new();
                response.extend_from_slice(&request[4..8]);
                response.put_i16(0);
                response.put_u8(2);
                response.put_i16(29);
                response.put_i16(minimum);
                response.put_i16(maximum);
                response.put_u8(0);
                response.put_i32(0);
                response.put_u8(0);
                socket
                    .write_all(&i32::try_from(response.len()).expect("size").to_be_bytes())
                    .expect("size");
                socket.write_all(&response).expect("response");
                match socket.read(&mut size) {
                    Ok(0) | Err(_) => {}
                    Ok(_) => panic!(
                        "USER request or Metadata sent without a known compatible ACL version"
                    ),
                }
            });
            let session = Session::connect(&address, true, Duration::from_secs(2), None)
                .await
                .expect("session");
            let error = describe(
                &session,
                &AclBindingFilter {
                    resource_type: AclResourceType::User,
                    resource_name: Some("User:owner".into()),
                    pattern_type: AclPatternType::Literal,
                    principal: None,
                    host: None,
                    operation: AclOperation::Any,
                    permission_type: AclPermissionType::Any,
                },
            )
            .await
            .expect_err("v3 unavailable");
            drop(session);
            assert!(matches!(error, Error::Unsupported(_)));
            assert!(error.to_string().contains("DescribeAcls v3"));
            server.join().expect("server");
        }
    }
    #[test]
    fn official_codes_and_patterns_are_preserved() {
        assert_eq!(resource_code(AclResourceType::User), 7);
        assert_eq!(resource_code(AclResourceType::DelegationToken), 6);
        assert_eq!(operation_code(AclOperation::TwoPhaseCommit), 15);
        assert_eq!(operation_code(AclOperation::CreateTokens), 13);
        assert_eq!(operation_code(AclOperation::DescribeTokens), 14);
        assert_eq!(pattern_code(AclPatternType::Literal), 3);
        assert_eq!(pattern_code(AclPatternType::Match), 2);
        assert!(operation(99).is_err());
    }
    #[test]
    fn describe_response_rejects_every_truncated_prefix() {
        for v in [1, 2, 3] {
            let mut b = BytesMut::new();
            b.put_i32(0);
            b.put_i16(0);
            string(&mut b, None, v).expect("message");
            len(&mut b, 1, v).expect("resources");
            b.put_i8(7);
            string(&mut b, Some("User:alice"), v).expect("name");
            b.put_i8(3);
            len(&mut b, 1, v).expect("entries");
            string(&mut b, Some("User:bob"), v).expect("principal");
            string(&mut b, Some("*"), v).expect("host");
            b.put_i8(13);
            b.put_i8(3);
            tags(&mut b, v);
            tags(&mut b, v);
            tags(&mut b, v);
            let bytes = b.freeze();
            for n in 0..bytes.len() {
                assert!(
                    decode_describe(bytes.slice(..n), v).is_err(),
                    "version {v}, prefix {n}"
                );
            }
            let result = decode_describe(bytes, v).expect("response");
            assert_eq!(result[0].operation, AclOperation::CreateTokens);
            assert_eq!(result[0].resource_type, AclResourceType::User);
        }
    }
}
