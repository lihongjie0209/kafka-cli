// Test-only public SimpleDateFormat oracle. Never invoked by the product.
import java.nio.charset.StandardCharsets;
import java.nio.file.*;
import java.text.SimpleDateFormat;
import java.util.*;

class PerfCalendarOracle {
    public static void main(String[] args) throws Exception {
        for (String line : Files.readAllLines(Path.of(args[0]))) {
            String[] fields = line.split("\t", 4);
            SimpleDateFormat format = new SimpleDateFormat(fields[3], Locale.forLanguageTag(fields[0]));
            format.setTimeZone(TimeZone.getTimeZone(fields[1]));
            String value = format.format(new Date(Long.parseLong(fields[2])));
            System.out.println(Base64.getEncoder().encodeToString(value.getBytes(StandardCharsets.UTF_8)));
        }
    }
}
