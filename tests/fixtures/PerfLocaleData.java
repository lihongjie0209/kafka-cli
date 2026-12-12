// Regenerates factual locale/TZ tables from the public JDK APIs for native use.
// No JDK implementation source is copied. Java is never invoked by the product.
import java.io.*;
import java.nio.charset.StandardCharsets;
import java.text.*;
import java.time.*;
import java.time.zone.*;
import java.util.*;
import java.util.zip.GZIPOutputStream;

public class PerfLocaleData {
    static final TimeZone UTC = TimeZone.getTimeZone("UTC");
    static final List<Object> nameLists = new ArrayList<>();
    static final Map<List<String>, Integer> nameIndex = new HashMap<>();
    static final String[] NUMBERING = {"latn","arab","arabext","bali","beng","deva","fullwide","gujr","guru","java","khmr","knda","laoo","lana","lanatham","lepc","limb","mlym","mong","mtei","mymr","mymrshan","nkoo","olck","orya","saur","sund","talu","tamldec","telu","thai","tibt","vaii"};

    static Date date(int year, int month, int day) {
        GregorianCalendar value = new GregorianCalendar(UTC, Locale.ROOT);
        value.clear();
        value.set(Calendar.ERA, year < 1 ? GregorianCalendar.BC : GregorianCalendar.AD);
        value.set(Calendar.YEAR, year < 1 ? 1 - year : year);
        value.set(Calendar.MONTH, month - 1);
        value.set(Calendar.DAY_OF_MONTH, day);
        value.set(Calendar.HOUR_OF_DAY, 12);
        return value.getTime();
    }
    static String format(Locale locale, String pattern, Date date) {
        SimpleDateFormat formatter = new SimpleDateFormat(pattern, locale);
        formatter.setTimeZone(UTC);
        return formatter.format(date);
    }
    static List<String> months(Locale locale, String pattern) {
        List<String> result = new ArrayList<>();
        for (int month = 1; month <= 12; month++) {
            String text = format(locale, pattern, date(2020, month, 15));
            if (pattern.startsWith("'#'")) text = text.substring(1, text.indexOf('#', 1));
            result.add(text);
        }
        return result;
    }
    static Map<String,Object> number(Locale locale) {
        DecimalFormatSymbols symbols = DecimalFormatSymbols.getInstance(locale);
        DecimalFormat numbers = (DecimalFormat) NumberFormat.getIntegerInstance(locale);
        return Map.of("zero", String.valueOf(symbols.getZeroDigit()), "negative_prefix", numbers.getNegativePrefix(), "negative_suffix", numbers.getNegativeSuffix());
    }
    static Map<String,Object> symbols(Locale locale) {
        Map<String,Object> result = new TreeMap<>();
        Calendar calendar = Calendar.getInstance(UTC, locale);
        result.put("calendar", calendar.getCalendarType());
        result.put("first", calendar.getFirstDayOfWeek() - 1);
        result.put("minimal", calendar.getMinimalDaysInFirstWeek());
        result.put("months", months(locale, "'#'MMMM'#'d"));
        result.put("months_short", months(locale, "'#'MMM'#'d"));
        result.put("months_alone", months(locale, "MMMM"));
        result.put("months_short_alone", months(locale, "MMM"));
        result.put("standalone", months(locale, "LLLL"));
        result.put("standalone_short", months(locale, "LLL"));
        List<String> days = new ArrayList<>(), shortDays = new ArrayList<>();
        for (int day = 5; day < 12; day++) {
            days.add(format(locale, "EEEE", date(2020, 1, day)));
            shortDays.add(format(locale, "EEE", date(2020, 1, day)));
        }
        result.put("weekdays", days);
        result.put("weekdays_short", shortDays);
        result.put("am_pm", Arrays.asList(DateFormatSymbols.getInstance(locale).getAmPmStrings()));
        result.put("number", number(locale));
        Map<Integer,String> eraShort = new TreeMap<>(), eraLong = new TreeMap<>();
        for (int[] probe : new int[][]{{-42,1,1},{1800,1,1},{1868,1,2},{1912,8,1},{1927,1,1},{1990,1,1},{2020,1,1}}) {
            Date instant = date(probe[0],probe[1],probe[2]);
            calendar.setTime(instant);
            eraShort.put(calendar.get(Calendar.ERA), format(locale,"G",instant));
            eraLong.put(calendar.get(Calendar.ERA), format(locale,"GGGG",instant));
        }
        result.put("eras", eraShort);
        result.put("eras_long", eraLong);
        result.put("first_year_short", format(locale,"y", date(2019,5,2)));
        result.put("first_year_long", format(locale,"yyyy", date(2019,5,2)));
        return result;
    }
    static Map<String,Object> zones(Locale locale) {
        Map<String,Object> result = new TreeMap<>();
        for (String[] row : DateFormatSymbols.getInstance(locale).getZoneStrings()) {
            List<String> names = List.copyOf(Arrays.asList(row).subList(1, row.length));
            Integer id = nameIndex.get(names);
            if (id == null) { id = nameLists.size(); nameIndex.put(names,id); nameLists.add(names); }
            result.put(row[0],id);
        }
        for (String id : TimeZone.getAvailableIDs()) if (!result.containsKey(id)) {
            TimeZone zone=TimeZone.getTimeZone(id);
            List<String> values=List.of(zone.getDisplayName(false,TimeZone.LONG,locale),zone.getDisplayName(false,TimeZone.SHORT,locale),zone.getDisplayName(true,TimeZone.LONG,locale),zone.getDisplayName(true,TimeZone.SHORT,locale));
            Integer index=nameIndex.get(values);
            if(index==null) {index=nameLists.size();nameIndex.put(values,index);nameLists.add(values);}
            result.put(id,index);
        }
        return result;
    }
    static Map<String,Object> rules(String id) {
        TimeZone legacy = TimeZone.getTimeZone(id);
        TreeSet<Long> candidates = new TreeSet<>();
        long beginning = Instant.parse("1900-01-01T00:00:00Z").getEpochSecond();
        long ending = Instant.parse("2800-01-01T00:00:00Z").getEpochSecond();
        candidates.add(beginning);
        for(int year=1900;year<2800;year++) for(int month=1;month<=12;month++)
            candidates.add(LocalDate.of(year,month,1).atStartOfDay(ZoneOffset.UTC).toEpochSecond());
        ZoneRules rules = legacy.toZoneId().getRules();
        for (ZoneOffsetTransition transition : rules.getTransitions()) {
            long instant = transition.toEpochSecond();
            if (instant >= beginning && instant < ending) candidates.add(instant);
        }
        for (int year=1900;year<2800;year++) for (ZoneOffsetTransitionRule rule : rules.getTransitionRules()) {
            long instant = rule.createTransition(year).toEpochSecond();
            if (instant >= beginning && instant < ending) candidates.add(instant);
        }
        List<Object> transitions = new ArrayList<>();
        int lastOffset = Integer.MIN_VALUE;
        boolean lastDst = false;
        long previous=beginning;
        for (long second : candidates) {
            Date instant = new Date(second * 1000);
            int offset = legacy.getOffset(instant.getTime()) / 1000;
            boolean daylight = legacy.inDaylightTime(instant);
            if (offset != lastOffset || daylight != lastDst) {
                long boundary=second;
                if(lastOffset!=Integer.MIN_VALUE) {
                    long low=previous,high=second;
                    while(high-low>1) {
                        long middle=low+(high-low)/2;
                        Date probe=new Date(middle*1000);
                        if(legacy.getOffset(probe.getTime())/1000==lastOffset && legacy.inDaylightTime(probe)==lastDst) low=middle;
                        else high=middle;
                    }
                    boundary=high;
                }
                transitions.add(List.of(boundary,offset,daylight));
            }
            lastOffset=offset; lastDst=daylight;
            previous=second;
        }
        return Map.of("before", legacy.getOffset(Long.MIN_VALUE)/1000, "transitions", transitions);
    }
    static String quote(String value) {
        StringBuilder result = new StringBuilder("\"");
        for (int i=0;i<value.length();i++) {
            char c=value.charAt(i);
            if (c=='"' || c=='\\') result.append('\\').append(c);
            else if (c<32) result.append(String.format(Locale.ROOT,"\\u%04x",(int)c));
            else result.append(c);
        }
        return result.append('"').toString();
    }
    static void json(Writer out, Object value) throws IOException {
        if (value instanceof Map<?,?> map) {
            out.write('{'); boolean first=true;
            for (Map.Entry<?,?> entry : map.entrySet()) {
                if (!first) out.write(','); first=false;
                out.write(quote(entry.getKey().toString())); out.write(':'); json(out,entry.getValue());
            }
            out.write('}');
        } else if (value instanceof Collection<?> values) {
            out.write('['); boolean first=true;
            for (Object entry : values) { if(!first) out.write(','); first=false; json(out,entry); }
            out.write(']');
        } else if (value instanceof String text) out.write(quote(text));
        else out.write(value.toString());
    }
    public static void main(String[] args) throws Exception {
        Map<String,Object> basic = new TreeMap<>(), names = new TreeMap<>(), zoneRules = new TreeMap<>();
        TreeMap<String,Locale> locales = new TreeMap<>();
        for (Locale locale : Locale.getAvailableLocales()) locales.put(locale.toLanguageTag(),locale);
        int count=0;
        for (Map.Entry<String,Locale> entry : locales.entrySet()) {
            Locale locale=entry.getValue();
            Map<String,Object> calendars = new TreeMap<>();
            for (String type : List.of("gregory","buddhist","japanese")) calendars.put(type, symbols(new Locale.Builder().setLocale(locale).setUnicodeLocaleKeyword("ca",type).build()));
            Calendar calendar=Calendar.getInstance(UTC,locale);
            Map<String,Object> numbers=new TreeMap<>();
            for (String system : NUMBERING) numbers.put(system, number(new Locale.Builder().setLocale(locale).setUnicodeLocaleKeyword("nu",system).build()));
            basic.put(entry.getKey(),Map.of("default",calendar.getCalendarType(),"default_symbols",symbols(locale),"calendars",calendars,"numbers",numbers));
            names.put(entry.getKey(),zones(locale));
            if (++count%50==0) System.err.println("locale data: "+count+"/"+locales.size());
        }
        for (String id : new TreeSet<>(Arrays.asList(TimeZone.getAvailableIDs()))) zoneRules.put(id,rules(id));
        Map<String,Object> data = new TreeMap<>();
        data.put("java_version",System.getProperty("java.version")); data.put("provider","CLDR,COMPAT (JDK default)");
        data.put("tzdb",ZoneRulesProvider.getVersions("UTC").lastKey());
        data.put("locales",basic); data.put("zone_names",names); data.put("name_lists",nameLists); data.put("zones",zoneRules);
        try (Writer out = new OutputStreamWriter(new GZIPOutputStream(new FileOutputStream(args[0])), StandardCharsets.UTF_8)) { json(out,data); }
        System.err.println("generated "+basic.size()+" locales, "+zoneRules.size()+" zones, "+nameLists.size()+" name lists");
    }
}
