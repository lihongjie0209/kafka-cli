// Generated asset references; regenerate with GenerateJdkMultibyte.java.
use super::FrozenTable;
use std::sync::OnceLock;

pub(super) static TABLES: [FrozenTable; 56] = [
    FrozenTable {
        name: "Big5-HKSCS",
        encoded: include_str!("charset_data/Big5-HKSCS.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "Big5",
        encoded: include_str!("charset_data/Big5.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "EUC-JP",
        encoded: include_str!("charset_data/EUC-JP.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "EUC-KR",
        encoded: include_str!("charset_data/EUC-KR.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "GB18030",
        encoded: include_str!("charset_data/GB18030.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "GB2312",
        encoded: include_str!("charset_data/GB2312.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "GBK",
        encoded: include_str!("charset_data/GBK.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "JIS_X0212-1990",
        encoded: include_str!("charset_data/JIS_X0212-1990.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "Shift_JIS",
        encoded: include_str!("charset_data/Shift_JIS.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "windows-31j",
        encoded: include_str!("charset_data/windows-31j.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-Big5-HKSCS-2001",
        encoded: include_str!("charset_data/x-Big5-HKSCS-2001.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-Big5-Solaris",
        encoded: include_str!("charset_data/x-Big5-Solaris.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-EUC-TW",
        encoded: include_str!("charset_data/x-EUC-TW.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-IBM1381",
        encoded: include_str!("charset_data/x-IBM1381.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-IBM1383",
        encoded: include_str!("charset_data/x-IBM1383.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-IBM29626C",
        encoded: include_str!("charset_data/x-IBM29626C.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-IBM300",
        encoded: include_str!("charset_data/x-IBM300.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-IBM33722",
        encoded: include_str!("charset_data/x-IBM33722.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-IBM834",
        encoded: include_str!("charset_data/x-IBM834.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-IBM942",
        encoded: include_str!("charset_data/x-IBM942.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-IBM942C",
        encoded: include_str!("charset_data/x-IBM942C.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-IBM943",
        encoded: include_str!("charset_data/x-IBM943.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-IBM943C",
        encoded: include_str!("charset_data/x-IBM943C.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-IBM948",
        encoded: include_str!("charset_data/x-IBM948.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-IBM949",
        encoded: include_str!("charset_data/x-IBM949.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-IBM949C",
        encoded: include_str!("charset_data/x-IBM949C.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-IBM950",
        encoded: include_str!("charset_data/x-IBM950.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-IBM964",
        encoded: include_str!("charset_data/x-IBM964.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-IBM970",
        encoded: include_str!("charset_data/x-IBM970.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-JIS0208",
        encoded: include_str!("charset_data/x-JIS0208.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-Johab",
        encoded: include_str!("charset_data/x-Johab.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-MS932_0213",
        encoded: include_str!("charset_data/x-MS932_0213.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-MS950-HKSCS-XP",
        encoded: include_str!("charset_data/x-MS950-HKSCS-XP.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-MS950-HKSCS",
        encoded: include_str!("charset_data/x-MS950-HKSCS.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-PCK",
        encoded: include_str!("charset_data/x-PCK.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-SJIS_0213",
        encoded: include_str!("charset_data/x-SJIS_0213.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-euc-jp-linux",
        encoded: include_str!("charset_data/x-euc-jp-linux.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-eucJP-Open",
        encoded: include_str!("charset_data/x-eucJP-Open.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-mswin-936",
        encoded: include_str!("charset_data/x-mswin-936.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-windows-949",
        encoded: include_str!("charset_data/x-windows-949.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-windows-950",
        encoded: include_str!("charset_data/x-windows-950.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "ISO-2022-CN",
        encoded: include_str!("charset_data/ISO-2022-CN.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "ISO-2022-JP-2",
        encoded: include_str!("charset_data/ISO-2022-JP-2.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "ISO-2022-JP",
        encoded: include_str!("charset_data/ISO-2022-JP.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "ISO-2022-KR",
        encoded: include_str!("charset_data/ISO-2022-KR.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-IBM1364",
        encoded: include_str!("charset_data/x-IBM1364.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-IBM930",
        encoded: include_str!("charset_data/x-IBM930.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-IBM933",
        encoded: include_str!("charset_data/x-IBM933.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-IBM935",
        encoded: include_str!("charset_data/x-IBM935.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-IBM937",
        encoded: include_str!("charset_data/x-IBM937.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-IBM939",
        encoded: include_str!("charset_data/x-IBM939.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-ISO-2022-CN-CNS",
        encoded: include_str!("charset_data/x-ISO-2022-CN-CNS.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-ISO-2022-CN-GB",
        encoded: include_str!("charset_data/x-ISO-2022-CN-GB.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-windows-50220",
        encoded: include_str!("charset_data/x-windows-50220.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-windows-50221",
        encoded: include_str!("charset_data/x-windows-50221.b64"),
        decoded: OnceLock::new(),
    },
    FrozenTable {
        name: "x-windows-iso2022jp",
        encoded: include_str!("charset_data/x-windows-iso2022jp.b64"),
        decoded: OnceLock::new(),
    },
];
