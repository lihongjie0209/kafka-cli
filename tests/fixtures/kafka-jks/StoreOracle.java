// Test-only OpenJDK oracle. Never invoked by the Rust CLI at runtime.
import java.nio.file.*;
import java.io.*;
import java.security.*;
import java.security.cert.*;

class StoreOracle {
    public static void main(String[] args) throws Exception {
        Path root = Path.of(args[0]);
        char[] storePass = "jks-store-password".toCharArray();
        char[] keyPass = "jks-key-password".toCharArray();
        for (String ca : new String[]{"server-ca", "rogue-ca"}) {
            KeyStore store = KeyStore.getInstance("JKS");
            store.load(null, storePass);
            try (InputStream in = Files.newInputStream(root.resolve(ca + ".pem"))) {
                store.setCertificateEntry("CA-密碼", CertificateFactory.getInstance("X.509").generateCertificate(in));
            }
            try (OutputStream out = Files.newOutputStream(root.resolve(ca + ".jks"))) {
                store.store(out, storePass);
            }
        }
        for (String name : new String[]{"client", "wrong-client", "ec-client"}) {
            KeyStore source = KeyStore.getInstance("PKCS12");
            try (InputStream in = Files.newInputStream(root.resolve(name + ".p12"))) {
                source.load(in, "fixture-store".toCharArray());
            }
            String alias = null;
            var aliases = source.aliases();
            while (aliases.hasMoreElements()) {
                String candidate = aliases.nextElement();
                if (source.isKeyEntry(candidate)) { alias = candidate; break; }
            }
            if (alias == null) throw new IllegalStateException("oracle missing key");
            KeyStore target = KeyStore.getInstance("JKS");
            target.load(null, storePass);
            target.setKeyEntry("TLS-🔑", source.getKey(alias, "fixture-store".toCharArray()), keyPass, source.getCertificateChain(alias));
            try (OutputStream out = Files.newOutputStream(root.resolve(name + ".jks"))) {
                target.store(out, storePass);
            }
            // Different non-ASCII store and key passwords, including a surrogate
            // pair, exercise Java's UTF-16 password encoding independently.
            KeyStore unicode = KeyStore.getInstance("JKS");
            unicode.load(null, "密碼🔑".toCharArray());
            unicode.setKeyEntry("TLS-🔑", source.getKey(alias, "fixture-store".toCharArray()), "鍵🔐".toCharArray(), source.getCertificateChain(alias));
            try (OutputStream out = Files.newOutputStream(root.resolve(name + "-unicode.jks"))) {
                unicode.store(out, "密碼🔑".toCharArray());
            }
        }
    }
}
