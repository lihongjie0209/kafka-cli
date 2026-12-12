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
        KeyStore multi = KeyStore.getInstance("JKS");
        multi.load(null, storePass);
        for (String name : new String[]{"client", "ec-client", "wrong-client"}) {
            KeyStore source = KeyStore.getInstance("JKS");
            try (InputStream in = Files.newInputStream(root.resolve(name + ".jks"))) { source.load(in, storePass); }
            String alias = name.equals("client") ? "rsa-client" : name.equals("ec-client") ? "ec-client" : "untrusted";
            String password = name.equals("client") ? "rsa-key-password" : name.equals("ec-client") ? "ec-key-password" : "rogue-key-password";
            multi.setKeyEntry(alias, source.getKey("TLS-🔑", keyPass), password.toCharArray(), source.getCertificateChain("TLS-🔑"));
            if (name.equals("client")) multi.setCertificateEntry("cert-only", source.getCertificate("TLS-🔑"));
        }
        try (OutputStream out = Files.newOutputStream(root.resolve("multi-key.jks"))) { multi.store(out, storePass); }
        for (String kind : new String[]{"JCEKS", "PKCS12"}) {
            for (String name : new String[]{"server-ca", "rogue-ca", "multi-key"}) {
                KeyStore source = KeyStore.getInstance("JKS");
                try (InputStream in = Files.newInputStream(root.resolve(name + ".jks"))) { source.load(in, storePass); }
                KeyStore target = KeyStore.getInstance(kind); target.load(null, storePass);
                var entries = source.aliases();
                while (entries.hasMoreElements()) {
                    String alias = entries.nextElement();
                    if (source.isKeyEntry(alias)) {
                        String password = alias.equals("rsa-client") ? "rsa-key-password" : alias.equals("ec-client") ? "ec-key-password" : "rogue-key-password";
                        target.setKeyEntry(alias, source.getKey(alias, password.toCharArray()), password.toCharArray(), source.getCertificateChain(alias));
                    } else target.setCertificateEntry(alias, source.getCertificate(alias));
                }
                try (OutputStream out = Files.newOutputStream(root.resolve(name + "." + kind.toLowerCase(java.util.Locale.ENGLISH)))) { target.store(out, storePass); }
            }
        }
    }
}
