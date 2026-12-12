# Performance date formatting: native locale and complete calendar support

## Current implementation (N08)

The original bounded implementation below has been superseded by the native
calendar/data engine described in [PERF_LOCALE_DATA.md](PERF_LOCALE_DATA.md).
Both consumer performance routes now accept `--date-locale` and
`--date-timezone`; default locale remains explicit US, not the host LANG.
Gregorian/Julian cutover, BCE, Buddhist/Japanese calendars, localized digits,
week rules, 1,068 locale tags and 632 timezone IDs are native. Year 10000 and
the complete signed-long millisecond endpoints no longer depend on chrono's
representable date range. Unknown timezone IDs fail before connecting.

Executed on the parent integration tree: 24,712 explicit locale/calendar/zone
oracle cases and the existing 33,280 US/DST cases passed; historical/host-locale
checks now assert exact equality instead of rejection. Two native CLI tests
passed with empty PATH, covering four selected locale outputs without a broker
and pre-connect timezone validation on both performance command routes. Full
parent library regression was 436 passed / 2 ignored at this checkpoint.
These are scoped checkpoint results, not the final whole-project completion
or a claim of a new release/musl build. The data engine's targeted strict
Clippy checks passed before subsequent auth integration.

## Historical bounded implementation and evidence

The remainder records the earlier implementation and its then-current limits.
Its rejection boundaries are **not** current product restrictions.

The runtime formatter is Rust (`chrono` plus existing `libc`), with no new
dependencies, Java invocation, locale library or bundled calendar data. Java is
used only by the independent test oracle in `PerfDateOracle.java`.

The deterministic default is **Locale.US**: English text, Gregorian AD dates,
Sunday as first day of week and one minimal day in the first week. Host LANG/
LC_* does not select another locale/calendar. This matches an explicit
`new SimpleDateFormat(pattern, Locale.US)`; it does not claim to reproduce every
JVM's ambient default locale.

Supported pattern fields are `G y Y M L w W D d F E u a H k K h m s S z Z X`.
Quotes, doubled apostrophes, literal percent, minimum numeric widths and the
two-digit year rule retain their existing behavior. New fields:

| Field | Locale.US meaning |
| --- | --- |
| Y | Week year, distinct from calendar y near year-end; YY truncates to two digits |
| w | Week of year, using Sunday/minimum-one rules rather than ISO weeks |
| W | Week of month, including a possible sixth partial week |
| F | Occurrence of this weekday within the month (1–5) |
| G | AD in the supported Gregorian range, including long field widths |
| L | Standalone month; English text agrees with M, numeric widths remain numeric |

For example, December 27, 2020 belongs to US week 1 of week-year 2021; January
1, 2021 is not ISO week-year 2020 here. May 31, 2021 has W=6 and F=5.
Milliseconds remain integer calendar milliseconds, not a decimal fraction.

## Explicit calendar and timezone boundaries

- Dates before local year 1583 are rejected, including BCE and the mixed
  Julian/Gregorian cutover year. No proleptic-Gregorian output is silently
  presented as Java's default mixed calendar. This also avoids incorrect ordinal
  and week fields in the shortened cutover year.
- Before epoch `-2208988800000` (1900-01-01 UTC), only the recognized fixed
  UTC/GMT aliases are supported. Regional historical offset conventions in Java
  and OS timezone data can differ. UTC Gregorian years 1583–1899 are tested.
- Year 10000 is supported and Java-differential-tested; fields are not capped
  to four digits. Unrepresentable chrono instants return errors. A one-day
  safety margin at chrono's extreme endpoints is rejected before OS conversion;
  local offset overflow is also checked before date-field access. This does not
  claim Java's entire signed-long millisecond range.
- Offsets and DST flags use the existing OS timezone data and `localtime_r`
  behavior. Named English zones remain the bounded set in the formatter, with
  historical daylight names for Shanghai, Tokyo and Kolkata now included.
  Other display names reject `z` and can use numeric fields within the supported
  calendar/timezone bounds. Arbitrary CLDR names, calendars and identical results
  across differing OS/JDK timezone-data versions are not claimed.
- London 1969 keeps its existing standard +01:00 treatment without guessing DST
  from the numeric offset. Historical CDT/JDT/IDT selection follows the OS DST
  flag, independently verified against Java in the differential matrix.

`format_local` returns an explicit error outside this scope, never a fabricated
calendar result. The narrow performance CSV adapter emits a diagnostic and an
explicit `<date-format-error:...>` marker instead of silently substituting raw
epoch milliseconds. Share acknowledgement/completion and controller/storage
flows are unchanged.

## Executed verification

Baseline before this change: 1,456 real SimpleDateFormat cases over seven zones,
including negative epoch/London 1969, passed. Expanded oracle: **33,280** cases
over UTC, Shanghai, Tokyo, Kolkata, New York, Los Angeles, Berlin and London.
It covers new fields and widths, negative milliseconds, all days around selected
year/week boundaries, leap/non-leap centuries, DST transition milliseconds,
historical Asian DST, year 9999/10000 and existing quoting/numeric fields.

Separate checks compare historical UTC output while changing four host locale
environments and even the oracle's default locale to Thai; the explicit US
formatter remains unchanged. Valid Java dates outside native scope are checked
for explicit native rejection, including BCE, cutover, regional pre-1900 and
native extreme timestamps. Java is a real oracle, not a copy of the Rust logic.

```sh
CARGO_TARGET_DIR=/tmp/kafka-date-target CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 cargo test --locked --lib perf_date
CARGO_TARGET_DIR=/tmp/kafka-date-target CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 cargo test --locked --test perf_date_java_integration -- --ignored --nocapture
CARGO_TARGET_DIR=/tmp/kafka-date-target CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 cargo clippy --locked --lib --test perf_date_java_integration -- -D warnings
```

Specification references: [SimpleDateFormat](https://docs.oracle.com/en/java/javase/17/docs/api/java.base/java/text/SimpleDateFormat.html)
and [GregorianCalendar](https://docs.oracle.com/en/java/javase/17/docs/api/java.base/java/util/GregorianCalendar.html).
The executed oracle is OpenJDK Temurin 21.0.11. This is a date-specific audit,
not the global CLI compatibility report or raw native metrics matrix.
