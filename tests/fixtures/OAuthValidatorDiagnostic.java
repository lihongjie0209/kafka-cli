import java.io.IOException;
import java.util.List;
import java.util.Map;
import javax.security.auth.callback.Callback;
import javax.security.auth.callback.UnsupportedCallbackException;
import javax.security.auth.login.AppConfigurationEntry;
import org.apache.kafka.common.security.auth.AuthenticateCallbackHandler;
import org.apache.kafka.common.security.oauthbearer.OAuthBearerToken;
import org.apache.kafka.common.security.oauthbearer.OAuthBearerValidatorCallback;
import org.apache.kafka.common.security.oauthbearer.OAuthBearerValidatorCallbackHandler;

/** Test-only instrumentation around the unmodified official validator policy. */
public final class OAuthValidatorDiagnostic implements AuthenticateCallbackHandler {
    private final OAuthBearerValidatorCallbackHandler delegate = new OAuthBearerValidatorCallbackHandler();
    public void configure(Map<String, ?> config, String mechanism, List<AppConfigurationEntry> entries) {
        delegate.configure(config, mechanism, entries);
    }
    public void close() { delegate.close(); }
    public void handle(Callback[] callbacks) throws IOException, UnsupportedCallbackException {
        try {
            delegate.handle(callbacks);
        } catch (IOException | UnsupportedCallbackException | RuntimeException failure) {
            System.err.println("OAUTH_FIXTURE validator-exception");
            throw failure;
        }
        for (Callback callback : callbacks) {
            if (callback instanceof OAuthBearerValidatorCallback validation) {
                OAuthBearerToken token = validation.token();
                if (token == null) {
                    System.err.println("OAUTH_FIXTURE validator-rejected");
                } else {
                    // No token, principal, scope, provider text, or error description.
                    long now = System.currentTimeMillis();
                    String role = "client-a".equals(token.principalName()) ? "native" : "protocol";
                    System.err.println("OAUTH_FIXTURE validator-accepted now=" + now
                        + " expiry=" + token.lifetimeMs() + " start=" + token.startTimeMs() + " role=" + role);
                }
            }
        }
    }
}
