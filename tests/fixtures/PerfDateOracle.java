/* Test-only oracle: JDK SimpleDateFormat, no production runtime dependency. */
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.text.SimpleDateFormat;
import java.util.Base64;
import java.util.Date;
import java.util.Locale;
import java.util.TimeZone;

class PerfDateOracle {
    public static void main(String[] args) throws Exception {
        Locale.setDefault(args.length > 2 ? Locale.forLanguageTag(args[2]) : Locale.US);
        TimeZone.setDefault(TimeZone.getTimeZone(args[0]));
        for (String line : Files.readAllLines(Path.of(args[1]))) {
            String[] fields = line.split("\t", 2);
            try {
                String value = new SimpleDateFormat(fields[1], Locale.US).format(new Date(Long.parseLong(fields[0])));
                System.out.println(Base64.getEncoder().encodeToString(value.getBytes(StandardCharsets.UTF_8)));
            } catch (IllegalArgumentException error) {
                System.out.println("ERROR");
            }
        }
    }
}
