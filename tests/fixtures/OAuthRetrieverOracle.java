// Test-only Kafka 4.4 oracle. Writes the credential to a private fixture file,
// never stdout; the Rust product does not run this class or load Kafka JARs.
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;
import java.util.Map;
import java.util.Properties;
import javax.security.auth.login.AppConfigurationEntry;
import org.apache.kafka.common.config.AbstractConfig;
import org.apache.kafka.common.config.ConfigDef;
import org.apache.kafka.common.config.SaslConfigs;
import org.apache.kafka.common.security.oauthbearer.JwtRetriever;

public final class OAuthRetrieverOracle {
    public static void main(String[] args) throws Exception {
        Properties input = new Properties();
        try (var reader = Files.newBufferedReader(Path.of(args[0]))) {
            input.load(reader);
        }
        ConfigDef definition = new ConfigDef();
        SaslConfigs.addClientSaslSupport(definition);
        Map<String, ?> values = new AbstractConfig(definition, input, false).values();
        Class<?> selected = (Class<?>) values.get(SaslConfigs.SASL_OAUTHBEARER_JWT_RETRIEVER_CLASS);
        List<AppConfigurationEntry> jaas = List.of(new AppConfigurationEntry(
            "org.apache.kafka.common.security.oauthbearer.OAuthBearerLoginModule",
            AppConfigurationEntry.LoginModuleControlFlag.REQUIRED, Map.of()));
        try (JwtRetriever retriever = (JwtRetriever) selected.getDeclaredConstructor().newInstance()) {
            retriever.configure(values, "OAUTHBEARER", jaas);
            Files.writeString(Path.of(args[1]), retriever.retrieve());
        }
    }
}
