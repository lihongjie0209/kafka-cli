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

public class NativeJmxFixture {
    private static javax.management.remote.JMXConnectorServer running;
    public interface SampleMBean {
        long getValue();
        String getName();
        int getConnectionCount();
        int[] getValues();
        boolean isEnabled();
    }
    public static class Sample implements SampleMBean {
        public long getValue() { return 42L; }
        public String getName() { return "native-jmx-fixture"; }
        public int getConnectionCount() { return running.getConnectionIds().length; }
        public int[] getValues() { return new int[]{1, 2, 3}; }
        public boolean isEnabled() { return true; }
    }
    public static void main(String[] args) throws Exception {
        var flags = Arrays.asList(args);
        boolean auth = flags.contains("auth");
        boolean tls = flags.contains("tls") || flags.contains("remote-tls");
        boolean registryTls = flags.contains("tls");
        if (args[0].equals("query")) {
            var environment = new HashMap<String, Object>();
            if (auth) environment.put(javax.management.remote.JMXConnector.CREDENTIALS,
                new String[]{"fixture", "jmx-fixture-secret"});
            if (registryTls) environment.put("com.sun.jndi.rmi.factory.socket", new SslRMIClientSocketFactory());
            try (var client = JMXConnectorFactory.connect(new JMXServiceURL(args[1]), environment)) {
                var connection = client.getMBeanServerConnection();
                var object = new ObjectName("fixture:type=Sample");
                System.out.println(connection.getAttribute(object, "Value"));
                System.out.println(connection.getAttribute(object, "Name"));
                System.out.println(connection.getAttribute(object, "ConnectionCount"));
            }
            return;
        }
        System.setProperty("java.rmi.server.hostname", flags.contains("bad-host") ? "127.0.0.2" : "127.0.0.1");
        int port = Integer.parseInt(args[1]);
        var clientFactory = new SslRMIClientSocketFactory();
        var serverFactory = new SslRMIServerSocketFactory(null, null, flags.contains("mtls"));
        Registry registry = registryTls ? LocateRegistry.createRegistry(port, clientFactory, serverFactory)
            : LocateRegistry.createRegistry(port);
        MBeanServer server = ManagementFactory.getPlatformMBeanServer();
        server.registerMBean(new Sample(), new ObjectName("fixture:type=Sample"));
        var url = new JMXServiceURL("service:jmx:rmi:///jndi/rmi://127.0.0.1:" + port + "/jmxrmi");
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
                }
            }
        }
        finally { connector.stop(); UnicastRemoteObject.unexportObject(registry, true); }
    }
}
