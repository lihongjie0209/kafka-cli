// Test-only JCEKS/PKCS12 oracle. No plaintext private-key file is created.
import java.nio.file.*;
import java.io.*;
import java.security.*;
import java.util.*;

class NativeStoreOracle {
    static Path fixtures, output;
    static void limit(String name, Exception error) throws Exception {
        for (Throwable cause=error; cause!=null; cause=cause.getCause()) {
            if (cause.getMessage()!=null && cause.getMessage().contains("Password is not ASCII")) {
                System.out.println("JAVA_LIMIT " + name + " Password is not ASCII"); return;
            }
        }
        throw error;
    }
    static KeyStore source(String file) throws Exception {
        KeyStore store = KeyStore.getInstance("JKS");
        byte[] encoded = Base64.getMimeDecoder().decode(Files.readAllBytes(fixtures.resolve(file)));
        store.load(new ByteArrayInputStream(encoded), "密碼🔑".toCharArray());
        return store;
    }
    static void write(String kind, String name, String password, String rsaPassword, String ecPassword) throws Exception {
        KeyStore store = KeyStore.getInstance(kind);
        store.load(null, password.toCharArray());
        for (String identity : new String[]{"rsa", "ec"}) {
            KeyStore source = source(identity.equals("rsa") ? "client-unicode.b64" : "ec-client-unicode.b64");
            String keyPassword = identity.equals("rsa") ? rsaPassword : ecPassword;
            store.setKeyEntry(identity + "-client", source.getKey("TLS-🔑", "鍵🔐".toCharArray()), keyPassword.toCharArray(), source.getCertificateChain("TLS-🔑"));
            if (identity.equals("rsa")) store.setCertificateEntry("cert-only", source.getCertificate("TLS-🔑"));
        }
        ByteArrayOutputStream encoded = new ByteArrayOutputStream();
        store.store(encoded, password.toCharArray());
        KeyStore restored = KeyStore.getInstance(kind);
        restored.load(new ByteArrayInputStream(encoded.toByteArray()), password.toCharArray());
        for (String identity : new String[]{"rsa", "ec"}) {
            String keyPassword = identity.equals("rsa") ? rsaPassword : ecPassword;
            if (restored.getKey((identity + "-client").toUpperCase(Locale.ENGLISH), keyPassword.toCharArray()) == null) throw new AssertionError("missing key");
        }
        Files.writeString(output.resolve(name + ".b64"), Base64.getMimeEncoder().encodeToString(encoded.toByteArray()) + "\n");
        System.out.println("PASS " + name + " store+key readback");
    }
    public static void main(String[] args) throws Exception {
        if (args[0].equals("--inspect-native")) {
            Path root=Path.of(args[1]);
            for (String name : new String[]{"empty", "unicode"}) {
                String password=name.equals("empty") ? "" : "密碼🔑";
                try {
                    KeyStore store=KeyStore.getInstance("PKCS12");
                    try(InputStream in=Files.newInputStream(root.resolve("client-"+name+".pkcs12"))) { store.load(in,password.toCharArray()); }
                    if(store.getKey("rsa-client",password.toCharArray())==null) throw new AssertionError("missing identity");
                    System.out.println("PASS Java reads native PKCS12 "+name);
                } catch(Exception error) { if(name.equals("empty")) throw error; limit("native-PKCS12-unicode",error); }
            }
            return;
        }
        // Frozen smoke corpus uses low but genuine format iterations to keep
        // cross-architecture QEMU validation bounded; production limits remain
        // unchanged and the separate bounds tests exercise excessive costs.
        System.setProperty("jdk.jceks.iterationCount", "10000");
        fixtures=Path.of(args[0]); output=Path.of(args[1]); Files.createDirectories(output);
        write("JCEKS", "jceks-multi", "format-store-password", "rsa-key-password", "ec-key-password");
        write("JCEKS", "jceks-unicode", "密碼🔑", "rsa-key-password", "ec-key-password");
        write("JCEKS", "jceks-empty", "", "", "ec-key-password");
        write("PKCS12", "pkcs12-multi", "format-store-password", "rsa-key-password", "ec-key-password");
        write("PKCS12", "pkcs12-empty", "", "", "ec-key-password");
        try { write("PKCS12", "pkcs12-unicode-key", "format-store-password", "鍵🔐", "ec-key-password"); }
        catch (Exception error) { limit("pkcs12-unicode-key",error); }
        try { write("PKCS12", "pkcs12-unicode-store", "密碼🔑", "rsa-key-password", "ec-key-password"); }
        catch (Exception error) { limit("pkcs12-unicode-store",error); }
        Security.setProperty("keystore.pkcs12.keyProtectionAlgorithm", "PBEWithSHA1AndDESede");
        Security.setProperty("keystore.pkcs12.certProtectionAlgorithm", "PBEWithSHA1AndRC2_40");
        Security.setProperty("keystore.pkcs12.macAlgorithm", "HmacPBESHA1");
        write("PKCS12", "pkcs12-legacy", "format-store-password", "rsa-key-password", "ec-key-password");
        try { write("PKCS12", "pkcs12-legacy-unicode", "密碼🔑", "鍵🔐", "ec-key-password"); }
        catch (Exception error) { limit("pkcs12-legacy-unicode",error); }
    }
}
