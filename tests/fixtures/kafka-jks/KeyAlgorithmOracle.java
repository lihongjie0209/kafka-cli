// Test-only native-store oracle; never called by the product.
import java.nio.file.*;
import java.io.*;
import java.security.*;
import java.util.*;

class KeyAlgorithmOracle {
    public static void main(String[] args) throws Exception {
        Path root = Path.of(args[0]);
        char[] password = "fixture-store".toCharArray();
        char[] keyPassword = "jks-key-password".toCharArray();
        for (int i = 1; i < args.length; i++) {
            String name = args[i];
            KeyStore source = KeyStore.getInstance("PKCS12");
            try (InputStream in = Files.newInputStream(root.resolve(name + ".p12"))) {
                source.load(in, password);
            }
            String alias = source.aliases().nextElement();
            Key key = source.getKey(alias, password);
            String digest = HexFormat.of().formatHex(MessageDigest.getInstance("SHA-256").digest(key.getEncoded()));
            Files.writeString(root.resolve(name + ".sha256"), digest + "\n");
            for (String kind : new String[]{"JKS", "JCEKS", "PKCS12"}) {
                KeyStore target = KeyStore.getInstance(kind);
                target.load(null, password);
                target.setKeyEntry("identity", key, keyPassword, source.getCertificateChain(alias));
                Path path = root.resolve(name + "." + kind.toLowerCase(Locale.ROOT));
                try (OutputStream out = Files.newOutputStream(path)) { target.store(out, password); }
                KeyStore check = KeyStore.getInstance(kind);
                try (InputStream in = Files.newInputStream(path)) { check.load(in, password); }
                byte[] encoded = check.getKey("identity", keyPassword).getEncoded();
                String actual = HexFormat.of().formatHex(MessageDigest.getInstance("SHA-256").digest(encoded));
                if (!digest.equals(actual)) throw new AssertionError("private-key roundtrip mismatch");
                System.out.println("JAVA_KEY " + name + " " + kind + " " + key.getAlgorithm() + " sha256=" + digest);
            }
        }
        Arrays.fill(password, '\0');
        Arrays.fill(keyPassword, '\0');
    }
}
