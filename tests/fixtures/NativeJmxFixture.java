/* Test workload/oracle only. The Rust command never launches this class. */
import java.io.ObjectOutputStream;
import java.lang.management.ManagementFactory;
import java.nio.file.Files;
import java.nio.file.Path;
import java.rmi.registry.LocateRegistry;
import java.rmi.registry.Registry;
import java.rmi.server.UnicastRemoteObject;
import java.util.HashMap;
import java.util.Arrays;
import javax.rmi.ssl.SslRMIClientSocketFactory;
import javax.rmi.ssl.SslRMIServerSocketFactory;
import javax.management.MBeanServer;
import javax.management.ObjectName;
import javax.management.remote.JMXConnectorFactory;
import javax.management.remote.JMXServiceURL;
import javax.management.remote.JMXConnectorServerFactory;
import javax.management.openmbean.CompositeData;
import javax.management.openmbean.CompositeDataSupport;
import javax.management.openmbean.CompositeType;
import javax.management.openmbean.OpenType;
import javax.management.openmbean.SimpleType;

public class NativeJmxFixture {
    private static javax.management.remote.JMXConnectorServer running;
    public interface SampleMBean {
        long getValue();
        String getName();
        int getConnectionCount();
        int[] getValues();
        boolean isEnabled();
        long getUnavailable();
        CompositeData getComposite();
        java.util.Map<String, Object> getMapping();
        java.util.List<String> getNames();
        Thread.State getState();
        Class<?> getKind();
        long getTick();
        long getSlow();
    }
    public static class Sample implements SampleMBean {
        private final long value;
        public Sample() { this(42L); }
        public Sample(long value) { this.value = value; }
        public long getValue() { return value; }
        public String getName() { return "native-jmx-fixture"; }
        public int getConnectionCount() { return running.getConnectionIds().length; }
        public int[] getValues() { return new int[]{1, 2, 3}; }
        public boolean isEnabled() { return true; }
        public long getUnavailable() { throw new IllegalStateException("fixture unavailable"); }
        public CompositeData getComposite() {
            try {
                var names = new String[]{"count", "label"};
                var type = new CompositeType("fixture", "fixture", names, names, new OpenType<?>[]{SimpleType.LONG, SimpleType.STRING});
                return new CompositeDataSupport(type, java.util.Map.of("count", value, "label", "real-composite"));
            } catch (Exception error) { throw new IllegalStateException(error); }
        }
        public java.util.Map<String, Object> getMapping() {
            var values = new java.util.LinkedHashMap<String, Object>();
            values.put("count", value); values.put("active", true); return values;
        }
        public java.util.List<String> getNames() { return java.util.Arrays.asList("alpha", "beta"); }
        public Thread.State getState() { return Thread.State.RUNNABLE; }
        public Class<?> getKind() { return String.class; }
        private final java.util.concurrent.atomic.AtomicLong ticks = new java.util.concurrent.atomic.AtomicLong();
        public long getTick() { return ticks.incrementAndGet(); }
        public long getSlow() {
            try { Thread.sleep(2200); } catch (InterruptedException e) { Thread.currentThread().interrupt(); }
            System.gc();
            return ticks.incrementAndGet();
        }
    }
    public static void main(String[] args) throws Exception {
        if (args[0].equals("key-fingerprint")) {
            var store = java.security.KeyStore.getInstance(Path.of(args[1]).toFile(), args[2].toCharArray());
            byte[] encoded = store.getKey("identity", args[3].toCharArray()).getEncoded();
            System.out.println(java.util.HexFormat.of().formatHex(java.security.MessageDigest.getInstance("SHA-256").digest(encoded)));
            Arrays.fill(encoded, (byte) 0);
            return;
        }
        var flags = Arrays.asList(args);
        boolean auth = flags.contains("auth");
        boolean tls = flags.contains("tls") || flags.contains("remote-tls");
        boolean registryTls = flags.contains("tls");
        if (args[0].equals("query") || args[0].equals("query-names") || args[0].equals("query-batch") || args[0].equals("query-all")) {
            var environment = new HashMap<String, Object>();
            if (auth) environment.put(javax.management.remote.JMXConnector.CREDENTIALS,
                new String[]{"fixture", "jmx-fixture-secret"});
            if (registryTls) environment.put("com.sun.jndi.rmi.factory.socket", new SslRMIClientSocketFactory());
            try (var client = JMXConnectorFactory.connect(new JMXServiceURL(args[1]), environment)) {
                var connection = client.getMBeanServerConnection();
                if (args[0].equals("query-names")) {
                    for (var name : connection.queryNames(args[2].equals("null") ? null : new ObjectName(args[2]), null)
                            .stream().map(ObjectName::getCanonicalName).sorted().toList()) System.out.println(name);
                    return;
                }
                if (args[0].equals("query-batch") || args[0].equals("query-all")) {
                    var object = new ObjectName(args[2]);
                    var names = args[0].equals("query-all")
                        ? Arrays.stream(connection.getMBeanInfo(object).getAttributes()).map(javax.management.MBeanAttributeInfo::getName).toArray(String[]::new)
                        : args[3].split(",");
                    var attributes = connection.getAttributes(object, names);
                    for (var attribute : attributes.asList()) System.out.println(attribute.getName() + "=" + attribute.getValue());
                    return;
                }
                var object = new ObjectName("fixture:type=Sample");
                System.out.println(connection.getAttribute(object, "Value"));
                System.out.println(connection.getAttribute(object, "Name"));
                System.out.println(connection.getAttribute(object, "ConnectionCount"));
            }
            return;
        }
        boolean proxy = flags.contains("proxy");
        System.setProperty("java.rmi.server.hostname", flags.contains("bad-host") || proxy ? "127.0.0.2" : "127.0.0.1");
        int port = Integer.parseInt(args[1]);
        var clientFactory = new SslRMIClientSocketFactory();
        String cipherProperty = System.getProperty("fixture.tls.ciphers");
        String protocolProperty = System.getProperty("fixture.tls.protocols");
        var serverFactory = new SslRMIServerSocketFactory(
            cipherProperty == null ? null : cipherProperty.split(","),
            protocolProperty == null ? null : protocolProperty.split(","), flags.contains("mtls"));
        Registry registry = registryTls ? LocateRegistry.createRegistry(port, clientFactory, serverFactory)
            : LocateRegistry.createRegistry(port);
        MBeanServer server = ManagementFactory.getPlatformMBeanServer();
        server.registerMBean(new Sample(), new ObjectName("fixture:type=Sample"));
        server.registerMBean(new Sample(), new ObjectName("fixture:type=Sample,name=second"));
        server.registerMBean(new Sample(-7), new ObjectName("fixture:type=Other"));
        var url = new JMXServiceURL("service:jmx:rmi://" + (proxy ? "127.0.0.2:" + System.getProperty("fixture.remotePort") : "")
            + "/jndi/rmi://127.0.0.1:" + port + "/jmxrmi");
        var environment = new HashMap<String, Object>();
        if (auth) {
            environment.put(javax.management.remote.JMXConnectorServer.AUTHENTICATOR,
                (javax.management.remote.JMXAuthenticator) credentials -> {
                    if (!(credentials instanceof String[] values) || values.length != 2 ||
                        !values[0].equals("fixture") || !values[1].equals("jmx-fixture-secret"))
                        throw new SecurityException("Invalid credentials");
                    return new javax.security.auth.Subject();
                });
        }
        if (tls) {
            environment.put(javax.management.remote.rmi.RMIConnectorServer.RMI_CLIENT_SOCKET_FACTORY_ATTRIBUTE, clientFactory);
            environment.put(javax.management.remote.rmi.RMIConnectorServer.RMI_SERVER_SOCKET_FACTORY_ATTRIBUTE, serverFactory);
        }
        if (proxy) {
            environment.put(javax.management.remote.rmi.RMIConnectorServer.RMI_SERVER_SOCKET_FACTORY_ATTRIBUTE,
                (java.rmi.server.RMIServerSocketFactory) bindPort -> new java.net.ServerSocket(bindPort, 50,
                    java.net.InetAddress.getByName("127.0.0.1")));
        }
        if (registryTls) environment.put("com.sun.jndi.rmi.factory.socket", clientFactory);
        var connector = JMXConnectorServerFactory.newJMXConnectorServer(url, environment, server);
        running = connector;
        connector.start();
        try (var output = new ObjectOutputStream(Files.newOutputStream(Path.of(args[2])))) {
            output.writeObject(new ObjectName("fixture:type=Sample"));
        }
        System.out.println("READY " + url);
        System.out.flush();
        try {
            var input = new java.io.BufferedReader(new java.io.InputStreamReader(System.in));
            for (String line; (line = input.readLine()) != null;) {
                if (line.equals("count")) {
                    System.out.println("COUNT " + running.getConnectionIds().length);
                    System.out.flush();
                } else if (line.equals("ids")) {
                    var ids = Arrays.stream(running.getConnectionIds()).sorted()
                        .map(id -> java.util.Base64.getEncoder().encodeToString(id.getBytes(java.nio.charset.StandardCharsets.UTF_8)))
                        .toList();
                    System.out.println("IDS " + String.join(" ", ids));
                    System.out.flush();
                }
            }
        }
        finally { connector.stop(); UnicastRemoteObject.unexportObject(registry, true); }
    }
}
