# Native locale and calendar data

`src/perf_locale_data.json.gz` contains formatting facts obtained through public
`java.text`, `java.util` and `java.time` APIs, not JDK implementation code.
The generator is `PerfLocaleData.java`; Java is a development/test tool only.
The Rust formatter never spawns Java, changes `LANG`/`LC_*`/`TZ`, or loads classes.

Generation baseline: OpenJDK 21.0.11, its default CLDR/COMPAT locale providers,
CLDR v43, IANA tzdb 2026a. The data records 1,068 locale tags and 632 timezone
identifiers, localized names, number symbols and week rules. Calendar tables
include Gregorian, Buddhist and Japanese-imperial variants. Zone transitions
also retain changes in standard/daylight classification with unchanged offsets.
Settled future Gregorian rules repeat over a complete 400-year cycle.

Regeneration (from the repository root):

```sh
mkdir -p target/locale-generator
javac -d target/locale-generator tests/fixtures/PerfLocaleData.java
java -Xmx512m -XX:ActiveProcessorCount=2 -cp target/locale-generator \
  PerfLocaleData src/perf_locale_data.json.gz
```

Use the baseline JDK/provider configuration when reproducing byte-identical
tables. New JDK locale or tzdb releases require regeneration and a fresh oracle
comparison; the binary does not claim to discover future rules automatically.

`perf_calendar_java_integration` compares the native implementation directly
with `SimpleDateFormat`, including locale calendars/digits/week rules, quoted
literals, month context, BCE and the 1582 cutover, all available zone aliases,
and signed-long timestamp extremes. `perf_date_java_integration` retains the
earlier US/date/DST/host-locale differential and now checks historical dates
instead of rejecting them. Only tests invoke the JDK oracle.

The explicit CLI extensions `--date-locale` and `--date-timezone` apply to both
classic and Share consumer performance tools. Default locale remains `en-US`
for backwards compatibility. Valid custom GMT offsets are native; unknown
timezone identifiers are rejected rather than silently changed to GMT.

Unicode CLDR permission and attribution are retained in
`src/perf_locale_data.LICENSE`, and binary delivery includes that file in its
hashed license inventory. IANA timezone data is public domain; its license is
at https://data.iana.org/time-zones/tzdb/LICENSE. No JDK code is redistributed.

This document describes implementation and reproduction. The final merged-tree
test totals and CLI/broker acceptance remain pending until recorded separately;
an API-level differential is not a claim that every command path was exercised.
