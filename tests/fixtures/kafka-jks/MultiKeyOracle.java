// Test-only Sun JKS oracle; only encrypted store bytes and digests are exported.
import java.nio.file.*;
import java.io.*;
import java.security.*;
import java.util.*;

class MultiKeyOracle {
    public static void main(String[] args) throws Exception {
        Path fixtures = Path.of(args[0]), output = Path.of(args[1]);
        Files.createDirectories(output);
        KeyStore multi = KeyStore.getInstance("JKS");
        multi.load(null, "alias-store-password".toCharArray());
        StringBuilder json = new StringBuilder("[\n");
        for (String name : new String[]{"rsa", "ec"}) {
            String file = name.equals("rsa") ? "client-unicode.b64" : "ec-client-unicode.b64";
            byte[] encrypted = Base64.getMimeDecoder().decode(Files.readAllBytes(fixtures.resolve(file)));
            KeyStore source = KeyStore.getInstance("JKS");
            source.load(new ByteArrayInputStream(encrypted), "密碼🔑".toCharArray());
            Key key = source.getKey("TLS-🔑", "鍵🔐".toCharArray());
            String alias = name + "-client";
            multi.setKeyEntry(alias.toUpperCase(Locale.ENGLISH), key,
                (name + "-key-password").toCharArray(), source.getCertificateChain("TLS-🔑"));
            if (name.equals("rsa")) multi.setCertificateEntry("CERT-ONLY", source.getCertificate("TLS-🔑"));
        }
        ByteArrayOutputStream bytes = new ByteArrayOutputStream();
        multi.store(bytes, "alias-store-password".toCharArray());
        Files.writeString(output.resolve("multi-key.b64"), Base64.getMimeEncoder().encodeToString(bytes.toByteArray()) + "\n");
        KeyStore restored = KeyStore.getInstance("JKS");
        restored.load(new ByteArrayInputStream(bytes.toByteArray()), "alias-store-password".toCharArray());
        for (String name : new String[]{"rsa", "ec"}) {
            String alias = name + "-client";
            Key key = restored.getKey(alias.toUpperCase(Locale.ENGLISH), (name + "-key-password").toCharArray());
            byte[] privateBytes = key.getEncoded();
            String digest = HexFormat.of().formatHex(MessageDigest.getInstance("SHA-256").digest(privateBytes));
            Arrays.fill(privateBytes, (byte) 0);
            String cert = HexFormat.of().formatHex(MessageDigest.getInstance("SHA-256").digest(restored.getCertificate(alias).getEncoded()));
            json.append("  {\"alias\":\"").append(alias).append("\",\"key_sha256\":\"").append(digest)
                .append("\",\"cert_sha256\":\"").append(cert).append("\"}").append(name.equals("rsa") ? ",\n" : "\n");
        }
        if (restored.getKey("missing", "unused".toCharArray()) != null ||
            restored.getKey("cert-only", "unused".toCharArray()) != null) throw new AssertionError("alias kinds");
        Files.writeString(output.resolve("multi-key-oracle.json"), json.append("]\n").toString());
        System.out.println("PASS Sun JKS multi-key selection, case aliases and entry kinds");
    }
}
