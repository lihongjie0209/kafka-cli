//! Thin native GSS protocol adapter. Configuration parsing stays in the parent.
use std::sync::{Arc, OnceLock};

use crate::gssapi::{AcquireRequest, Acquirer, Session, context};
use krafka::auth::gssapi::{
    GssapiClientFactory, GssapiClientProvider, GssapiConversation, GssapiError,
    GssapiFactoryHandle, GssapiFuture, GssapiRequest, GssapiStart, GssapiStep,
};
use zeroize::Zeroizing;

pub(super) fn factory(
    template: AcquireRequest,
    pool: Arc<Acquirer>,
) -> crate::error::Result<GssapiFactoryHandle> {
    // Shared process resource bound; clients share the executor, not Sessions.
    // No second MIT instance, credential registry, config parser or KDC helper.
    static EXECUTOR: OnceLock<Result<Arc<context::Executor>, crate::gssapi::Error>> =
        OnceLock::new();
    let executor = EXECUTOR
        .get_or_init(|| context::Executor::new(2, 8, 64))
        .as_ref()
        .map_err(|_| {
            crate::error::Error::Config("native GSSAPI context executor unavailable".into())
        })?;
    Ok(GssapiFactoryHandle::new(Arc::new(Factory {
        template,
        pool,
        executor: Arc::clone(executor),
    })))
}

struct Factory {
    template: AcquireRequest,
    pool: Arc<Acquirer>,
    executor: Arc<context::Executor>,
}
struct Provider {
    session: Arc<Session>,
    executor: Arc<context::Executor>,
}
impl GssapiClientFactory for Factory {
    fn create_client(&self) -> Result<Arc<dyn GssapiClientProvider>, GssapiError> {
        Ok(Arc::new(Provider {
            session: Arc::new(Session::new(self.template.clone(), Arc::clone(&self.pool))),
            executor: Arc::clone(&self.executor),
        }))
    }
}
impl GssapiClientProvider for Provider {
    fn start(&self, request: GssapiRequest) -> GssapiFuture<'static, GssapiStart> {
        let executor = Arc::clone(&self.executor);
        let session = Arc::clone(&self.session);
        Box::pin(async move {
            let (conversation, initial) = context::Conversation::start(
                executor,
                session,
                request.service_name().to_owned(),
                request.hostname().to_owned(),
                request.deadline(),
                request.cancellation_flag(),
            )
            .await
            .map_err(safe_error)?;
            Ok((
                Box::new(Conversation(conversation)) as Box<dyn GssapiConversation>,
                step(initial),
            ))
        })
    }
}
struct Conversation(context::Conversation);
impl GssapiConversation for Conversation {
    fn step(&mut self, challenge: Zeroizing<Vec<u8>>) -> GssapiFuture<'_, GssapiStep> {
        Box::pin(async move { self.0.step(challenge).await.map(step).map_err(safe_error) })
    }
    fn confirm_broker_success(&mut self) -> Result<(), GssapiError> {
        self.0.confirm_broker_success().map_err(safe_error)
    }
    fn is_complete(&self) -> bool {
        self.0.is_complete()
    }
}
fn step(output: context::Step) -> GssapiStep {
    GssapiStep {
        token: output.token,
        final_client_response: output.final_client_response,
    }
}
const fn safe_error(error: crate::gssapi::Error) -> GssapiError {
    use crate::gssapi::Error;
    match error {
        Error::Busy => GssapiError::Capacity,
        Error::Cancelled => GssapiError::Cancelled,
        Error::Deadline => GssapiError::Deadline,
        Error::WorkerStopped => GssapiError::Unavailable,
        Error::InvalidOffer | Error::NoSupportedLayer => GssapiError::Protocol,
        Error::InvalidInput
        | Error::Gss { .. }
        | Error::Kerberos { .. }
        | Error::CacheNotRenewable
        | Error::RenewalWindowClosed
        | Error::RenewedTicketExpired => GssapiError::Authentication,
    }
}
