//! Standard JRMP DGC leases. No Java classes are loaded or executed.

use std::{
    sync::{Arc, Condvar, Mutex},
    thread::JoinHandle,
    time::Duration,
};

use crate::error::{Error, Result};

use super::{Remote, invoke, serial, transport::Transport};

const INTERFACE_HASH: i64 = -669_196_253_586_618_813;

fn descriptor(out: &mut Vec<u8>, name: &str, uid: i64, fields: &[(u8, &str, &str)]) -> Result<()> {
    out.push(0x72);
    serial::write_utf(out, name)?;
    out.extend_from_slice(&uid.to_be_bytes());
    out.push(2);
    out.extend_from_slice(
        &u16::try_from(fields.len())
            .map_err(|_| serial::invalid("DGC field count"))?
            .to_be_bytes(),
    );
    for (kind, name, class) in fields {
        out.push(*kind);
        serial::write_utf(out, name)?;
        if matches!(kind, b'L' | b'[') {
            serial::string(out, class)?;
        }
    }
    out.extend_from_slice(b"\x70\x78\x70");
    Ok(())
}

fn uid(out: &mut Vec<u8>, bytes: &[u8]) -> Result<()> {
    out.push(0x73);
    descriptor(
        out,
        "java.rmi.server.UID",
        1_086_053_664_494_604_050,
        &[
            (b'S', "count", ""),
            (b'J', "time", ""),
            (b'I', "unique", ""),
        ],
    )?;
    out.extend_from_slice(&bytes[12..14]);
    out.extend_from_slice(&bytes[4..12]);
    out.extend_from_slice(&bytes[..4]);
    Ok(())
}

fn vmid(out: &mut Vec<u8>, identity: &[u8; 16]) -> Result<()> {
    out.push(0x73);
    descriptor(
        out,
        "java.rmi.dgc.VMID",
        -538_642_295_484_486_218,
        &[(b'[', "addr", "[B"), (b'L', "uid", "Ljava/rmi/server/UID;")],
    )?;
    out.push(0x75);
    descriptor(out, "[B", -5_984_413_125_824_719_648, &[])?;
    out.extend_from_slice(&8i32.to_be_bytes());
    out.extend_from_slice(&identity[..8]);
    uid(out, &identity[2..])
}

fn object_ids(out: &mut Vec<u8>, remote: &Remote) -> Result<()> {
    out.push(0x75);
    descriptor(
        out,
        "[Ljava.rmi.server.ObjID;",
        -8_713_620_060_265_225_090,
        &[],
    )?;
    out.extend_from_slice(&1i32.to_be_bytes());
    out.push(0x73);
    descriptor(
        out,
        "java.rmi.server.ObjID",
        -6_386_392_263_968_365_220,
        &[
            (b'J', "objNum", ""),
            (b'L', "space", "Ljava/rmi/server/UID;"),
        ],
    )?;
    out.extend_from_slice(&remote.object_id[..8]);
    uid(out, &remote.object_id[8..])
}

fn endpoint(remote: &Remote) -> Remote {
    let mut endpoint = remote.clone();
    endpoint.object_id = [0; 22];
    endpoint.object_id[..8].copy_from_slice(&2i64.to_be_bytes());
    endpoint
}

fn arguments(remote: &Remote, identity: &[u8; 16], sequence: i64, dirty: bool) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    object_ids(&mut out, remote)?;
    out.extend_from_slice(b"\x77\x08");
    out.extend_from_slice(&sequence.to_be_bytes());
    if dirty {
        out.push(0x73);
        descriptor(
            &mut out,
            "java.rmi.dgc.Lease",
            -5_713_411_624_328_831_948,
            &[(b'J', "value", ""), (b'L', "vmid", "Ljava/rmi/dgc/VMID;")],
        )?;
        out.extend_from_slice(&60_000i64.to_be_bytes());
    }
    vmid(&mut out, identity)?;
    if !dirty {
        out.extend_from_slice(b"\x77\x01\x00");
    }
    Ok(out)
}

fn dirty(
    transport: &Transport,
    remote: &Remote,
    identity: &[u8; 16],
    sequence: i64,
    timeout: Duration,
) -> Result<Duration> {
    let value = invoke(
        transport,
        &endpoint(remote),
        1,
        INTERFACE_HASH,
        &arguments(remote, identity, sequence, true)?,
        timeout,
        false,
    )?;
    lease_interval(value.as_ref())
}

fn lease_interval(value: &serial::Value) -> Result<Duration> {
    let serial::Value::Object { class, fields, .. } = value else {
        return Err(serial::invalid("DGC lease result"));
    };
    if class != "java.rmi.dgc.Lease" {
        return Err(serial::invalid("DGC lease class"));
    }
    let Some(serial::Value::Scalar(value)) = fields.get("value").map(std::rc::Rc::as_ref) else {
        return Err(serial::invalid("DGC lease duration"));
    };
    let millis = value
        .as_u64()
        .filter(|millis| *millis > 0)
        .ok_or_else(|| serial::invalid("DGC nonpositive lease"))?;
    Ok(Duration::from_millis((millis / 2).max(1)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actual_grant_is_required_and_controls_renewal() {
        use std::{collections::BTreeMap, rc::Rc};
        let grant = |millis| serial::Value::Object {
            class: "java.rmi.dgc.Lease".into(),
            fields: BTreeMap::from([(
                "value".into(),
                Rc::new(serial::Value::Scalar(serde_json::json!(millis))),
            )]),
            annotations: Vec::new(),
        };
        assert_eq!(
            lease_interval(&grant(1000)).unwrap(),
            Duration::from_millis(500)
        );
        assert!(lease_interval(&grant(0)).is_err());
        assert!(lease_interval(&grant(-1)).is_err());
        assert!(lease_interval(&serial::Value::Null).is_err());
    }
}

type State = Arc<(Mutex<bool>, Condvar)>;

/// A live reference owns a real server-granted lease and independent renewal.
pub struct Lease {
    transport: Transport,
    remote: Remote,
    identity: [u8; 16],
    stop: State,
    failure: Arc<Mutex<Option<String>>>,
    worker: Option<JoinHandle<i64>>,
    timeout: Duration,
}

impl Lease {
    pub fn register(transport: &Transport, remote: &Remote, timeout: Duration) -> Result<Self> {
        let identity = *uuid::Uuid::new_v4().as_bytes();
        let interval = dirty(transport, remote, &identity, 0, timeout)?;
        let stop = Arc::new((Mutex::new(false), Condvar::new()));
        let failure = Arc::new(Mutex::new(None));
        let (state, error, transport_clone, remote_clone) = (
            stop.clone(),
            failure.clone(),
            transport.clone(),
            remote.clone(),
        );
        let worker = std::thread::spawn(move || {
            let mut sequence = 0i64;
            let mut interval = interval;
            loop {
                let (lock, wake) = &*state;
                let stopped = {
                    let guard = lock
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    let (guard, _) = wake
                        .wait_timeout_while(guard, interval, |stop| !*stop)
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    *guard
                };
                if stopped {
                    break;
                }
                sequence += 1;
                match dirty(
                    &transport_clone,
                    &remote_clone,
                    &identity,
                    sequence,
                    timeout,
                ) {
                    Ok(next) => interval = next,
                    Err(reason) => {
                        *error
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner) =
                            Some(reason.to_string());
                        break;
                    }
                }
            }
            sequence
        });
        Ok(Self {
            transport: transport.clone(),
            remote: remote.clone(),
            identity,
            stop,
            failure,
            worker: Some(worker),
            timeout,
        })
    }

    pub fn check(&self) -> Result<()> {
        let failure = self
            .failure
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if let Some(reason) = failure.as_ref() {
            return Err(Error::Usage(format!("JMX DGC renewal failed: {reason}")));
        }
        Ok(())
    }

    pub fn stop(&mut self, clean: bool) -> Result<()> {
        let Some(worker) = self.worker.take() else {
            return Ok(());
        };
        let (lock, wake) = &*self.stop;
        *lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = true;
        wake.notify_all();
        let sequence = worker
            .join()
            .map_err(|_| std::io::Error::other("JMX DGC worker panicked"))?;
        self.check()?;
        if clean {
            invoke(
                &self.transport,
                &endpoint(&self.remote),
                0,
                INTERFACE_HASH,
                &arguments(&self.remote, &self.identity, sequence, false)?,
                self.timeout,
                true,
            )?;
        }
        Ok(())
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        // Always stop the renewal thread. Explicit callers report clean errors.
        let _ = self.stop(false);
    }
}
