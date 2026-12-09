use crate::{Affix, Culture, CurrencyFormat, DateLocale, DateOrder};

const NBSP: char = '\u{a0}';

const fn affix(prefix: &'static str, suffix: &'static str) -> Affix {
    Affix { prefix, suffix }
}

const fn curr(
    symbol: &'static str,
    positive: Affix,
    negative: Affix,
    digits: u8,
) -> CurrencyFormat {
    CurrencyFormat {
        symbol,
        positive,
        negative,
        pq_positive: positive,
        pq_negative: negative,
        digits,
    }
}

const fn curr_pq(
    symbol: &'static str,
    positive: Affix,
    negative: Affix,
    pq_negative: Affix,
    digits: u8,
) -> CurrencyFormat {
    CurrencyFormat {
        symbol,
        positive,
        negative,
        pq_positive: positive,
        pq_negative,
        digits,
    }
}

const EN_MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const EN_MONTHS_ABBR: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const EN_DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
const EN_DAYS_ABBR: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const EN_UNITS: [&str; 4] = ["K", "M", "bn", "T"];

const DE_MONTHS: [&str; 12] = [
    "Januar",
    "Februar",
    "März",
    "April",
    "Mai",
    "Juni",
    "Juli",
    "August",
    "September",
    "Oktober",
    "November",
    "Dezember",
];
const DE_MONTHS_ABBR: [&str; 12] = [
    "Jan", "Feb", "Mär", "Apr", "Mai", "Jun", "Jul", "Aug", "Sep", "Okt", "Nov", "Dez",
];
const DE_DAYS: [&str; 7] = [
    "Sonntag",
    "Montag",
    "Dienstag",
    "Mittwoch",
    "Donnerstag",
    "Freitag",
    "Samstag",
];
const DE_DAYS_ABBR: [&str; 7] = ["So", "Mo", "Di", "Mi", "Do", "Fr", "Sa"];
const DE_UNITS: [&str; 4] = ["Tsd.", "Mio.", "Mrd.", "Bio."];

const ES_MONTHS: [&str; 12] = [
    "enero",
    "febrero",
    "marzo",
    "abril",
    "mayo",
    "junio",
    "julio",
    "agosto",
    "septiembre",
    "octubre",
    "noviembre",
    "diciembre",
];
const ES_MONTHS_ABBR: [&str; 12] = [
    "ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic",
];
const ES_DAYS: [&str; 7] = [
    "domingo",
    "lunes",
    "martes",
    "miércoles",
    "jueves",
    "viernes",
    "sábado",
];
const ES_DAYS_ABBR: [&str; 7] = ["dom", "lun", "mar", "mié", "jue", "vie", "sáb"];
const ES_UNITS: [&str; 4] = ["mil", "M", "mil M", "B"];

const FR_MONTHS: [&str; 12] = [
    "janvier",
    "février",
    "mars",
    "avril",
    "mai",
    "juin",
    "juillet",
    "août",
    "septembre",
    "octobre",
    "novembre",
    "décembre",
];
const FR_MONTHS_ABBR: [&str; 12] = [
    "janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.",
    "déc.",
];
const FR_DAYS: [&str; 7] = [
    "dimanche", "lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi",
];
const FR_DAYS_ABBR: [&str; 7] = ["dim.", "lun.", "mar.", "mer.", "jeu.", "ven.", "sam."];
const FR_UNITS: [&str; 4] = ["K", "M", "Md", "Bn"];

const IT_MONTHS: [&str; 12] = [
    "gennaio",
    "febbraio",
    "marzo",
    "aprile",
    "maggio",
    "giugno",
    "luglio",
    "agosto",
    "settembre",
    "ottobre",
    "novembre",
    "dicembre",
];
const IT_MONTHS_ABBR: [&str; 12] = [
    "gen", "feb", "mar", "apr", "mag", "giu", "lug", "ago", "set", "ott", "nov", "dic",
];
const IT_DAYS: [&str; 7] = [
    "domenica",
    "lunedì",
    "martedì",
    "mercoledì",
    "giovedì",
    "venerdì",
    "sabato",
];
const IT_DAYS_ABBR: [&str; 7] = ["dom", "lun", "mar", "mer", "gio", "ven", "sab"];
const IT_UNITS: [&str; 4] = ["mila", "Mln", "Mld", "Bln"];

const NL_MONTHS: [&str; 12] = [
    "januari",
    "februari",
    "maart",
    "april",
    "mei",
    "juni",
    "juli",
    "augustus",
    "september",
    "oktober",
    "november",
    "december",
];
const NL_MONTHS_ABBR: [&str; 12] = [
    "jan", "feb", "mrt", "apr", "mei", "jun", "jul", "aug", "sep", "okt", "nov", "dec",
];
const NL_DAYS: [&str; 7] = [
    "zondag",
    "maandag",
    "dinsdag",
    "woensdag",
    "donderdag",
    "vrijdag",
    "zaterdag",
];
const NL_DAYS_ABBR: [&str; 7] = ["zo", "ma", "di", "wo", "do", "vr", "za"];
const NL_UNITS: [&str; 4] = ["K", "mln.", "mld.", "bln."];

const PT_MONTHS: [&str; 12] = [
    "janeiro",
    "fevereiro",
    "março",
    "abril",
    "maio",
    "junho",
    "julho",
    "agosto",
    "setembro",
    "outubro",
    "novembro",
    "dezembro",
];
const PT_MONTHS_ABBR: [&str; 12] = [
    "jan", "fev", "mar", "abr", "mai", "jun", "jul", "ago", "set", "out", "nov", "dez",
];
const PT_DAYS: [&str; 7] = [
    "domingo",
    "segunda-feira",
    "terça-feira",
    "quarta-feira",
    "quinta-feira",
    "sexta-feira",
    "sábado",
];
const PT_DAYS_ABBR: [&str; 7] = ["dom", "seg", "ter", "qua", "qui", "sex", "sáb"];
const PT_UNITS: [&str; 4] = ["Mil", "Mi", "Bi", "Tri"];

const JA_MONTHS: [&str; 12] = [
    "1月", "2月", "3月", "4月", "5月", "6月", "7月", "8月", "9月", "10月", "11月", "12月",
];
const JA_DAYS: [&str; 7] = [
    "日曜日",
    "月曜日",
    "火曜日",
    "水曜日",
    "木曜日",
    "金曜日",
    "土曜日",
];
const JA_DAYS_ABBR: [&str; 7] = ["日", "月", "火", "水", "木", "金", "土"];
const JA_UNITS: [&str; 4] = ["千", "百万", "十億", "兆"];

const ZH_MONTHS: [&str; 12] = [
    "一月",
    "二月",
    "三月",
    "四月",
    "五月",
    "六月",
    "七月",
    "八月",
    "九月",
    "十月",
    "十一月",
    "十二月",
];
const ZH_MONTHS_ABBR: [&str; 12] = [
    "1月", "2月", "3月", "4月", "5月", "6月", "7月", "8月", "9月", "10月", "11月", "12月",
];
const ZH_DAYS: [&str; 7] = [
    "星期日",
    "星期一",
    "星期二",
    "星期三",
    "星期四",
    "星期五",
    "星期六",
];
const ZH_DAYS_ABBR: [&str; 7] = ["日", "一", "二", "三", "四", "五", "六"];
const ZH_CN_UNITS: [&str; 4] = ["千", "百万", "十亿", "万亿"];
const ZH_TW_UNITS: [&str; 4] = ["千", "百萬", "十億", "兆"];

const KO_MONTHS: [&str; 12] = [
    "1월", "2월", "3월", "4월", "5월", "6월", "7월", "8월", "9월", "10월", "11월", "12월",
];
const KO_DAYS: [&str; 7] = [
    "일요일",
    "월요일",
    "화요일",
    "수요일",
    "목요일",
    "금요일",
    "토요일",
];
const KO_DAYS_ABBR: [&str; 7] = ["일", "월", "화", "수", "목", "금", "토"];
const KO_UNITS: [&str; 4] = ["천", "백만", "십억", "조"];

const SV_MONTHS: [&str; 12] = [
    "januari",
    "februari",
    "mars",
    "april",
    "maj",
    "juni",
    "juli",
    "augusti",
    "september",
    "oktober",
    "november",
    "december",
];
const SV_MONTHS_ABBR: [&str; 12] = [
    "jan", "feb", "mar", "apr", "maj", "jun", "jul", "aug", "sep", "okt", "nov", "dec",
];
const SV_DAYS: [&str; 7] = [
    "söndag", "måndag", "tisdag", "onsdag", "torsdag", "fredag", "lördag",
];
const SV_DAYS_ABBR: [&str; 7] = ["sön", "mån", "tis", "ons", "tor", "fre", "lör"];
const SV_UNITS: [&str; 4] = ["tn", "mn", "md", "bn"];

const DA_MONTHS: [&str; 12] = [
    "januar",
    "februar",
    "marts",
    "april",
    "maj",
    "juni",
    "juli",
    "august",
    "september",
    "oktober",
    "november",
    "december",
];
const DA_MONTHS_ABBR: [&str; 12] = [
    "jan", "feb", "mar", "apr", "maj", "jun", "jul", "aug", "sep", "okt", "nov", "dec",
];
const DA_DAYS: [&str; 7] = [
    "søndag", "mandag", "tirsdag", "onsdag", "torsdag", "fredag", "lørdag",
];
const DA_DAYS_ABBR: [&str; 7] = ["søn", "man", "tir", "ons", "tor", "fre", "lør"];
const DA_UNITS: [&str; 4] = ["K", "mio.", "mia.", "bio."];

const NB_MONTHS: [&str; 12] = [
    "januar",
    "februar",
    "mars",
    "april",
    "mai",
    "juni",
    "juli",
    "august",
    "september",
    "oktober",
    "november",
    "desember",
];
const NB_MONTHS_ABBR: [&str; 12] = [
    "jan", "feb", "mar", "apr", "mai", "jun", "jul", "aug", "sep", "okt", "nov", "des",
];
const NB_UNITS: [&str; 4] = ["k", "mill.", "mrd.", "bill."];

const FI_MONTHS: [&str; 12] = [
    "tammikuu",
    "helmikuu",
    "maaliskuu",
    "huhtikuu",
    "toukokuu",
    "kesäkuu",
    "heinäkuu",
    "elokuu",
    "syyskuu",
    "lokakuu",
    "marraskuu",
    "joulukuu",
];
const FI_MONTHS_GEN: [&str; 12] = [
    "tammikuuta",
    "helmikuuta",
    "maaliskuuta",
    "huhtikuuta",
    "toukokuuta",
    "kesäkuuta",
    "heinäkuuta",
    "elokuuta",
    "syyskuuta",
    "lokakuuta",
    "marraskuuta",
    "joulukuuta",
];
const FI_MONTHS_ABBR: [&str; 12] = [
    "tammi", "helmi", "maalis", "huhti", "touko", "kesä", "heinä", "elo", "syys", "loka", "marras",
    "joulu",
];
const FI_DAYS: [&str; 7] = [
    "sunnuntai",
    "maanantai",
    "tiistai",
    "keskiviikko",
    "torstai",
    "perjantai",
    "lauantai",
];
const FI_DAYS_ABBR: [&str; 7] = ["su", "ma", "ti", "ke", "to", "pe", "la"];
const FI_UNITS: [&str; 4] = ["t.", "milj.", "mrd.", "bilj."];

const PL_MONTHS: [&str; 12] = [
    "styczeń",
    "luty",
    "marzec",
    "kwiecień",
    "maj",
    "czerwiec",
    "lipiec",
    "sierpień",
    "wrzesień",
    "październik",
    "listopad",
    "grudzień",
];
const PL_MONTHS_GEN: [&str; 12] = [
    "stycznia",
    "lutego",
    "marca",
    "kwietnia",
    "maja",
    "czerwca",
    "lipca",
    "sierpnia",
    "września",
    "października",
    "listopada",
    "grudnia",
];
const PL_MONTHS_ABBR: [&str; 12] = [
    "sty", "lut", "mar", "kwi", "maj", "cze", "lip", "sie", "wrz", "paź", "lis", "gru",
];
const PL_DAYS: [&str; 7] = [
    "niedziela",
    "poniedziałek",
    "wtorek",
    "środa",
    "czwartek",
    "piątek",
    "sobota",
];
const PL_DAYS_ABBR: [&str; 7] = ["niedz.", "pon.", "wt.", "śr.", "czw.", "pt.", "sob."];
const PL_UNITS: [&str; 4] = ["tys.", "mln", "mld", "bln"];

const RU_MONTHS: [&str; 12] = [
    "Январь",
    "Февраль",
    "Март",
    "Апрель",
    "Май",
    "Июнь",
    "Июль",
    "Август",
    "Сентябрь",
    "Октябрь",
    "Ноябрь",
    "Декабрь",
];
const RU_MONTHS_GEN: [&str; 12] = [
    "января",
    "февраля",
    "марта",
    "апреля",
    "мая",
    "июня",
    "июля",
    "августа",
    "сентября",
    "октября",
    "ноября",
    "декабря",
];
const RU_MONTHS_ABBR: [&str; 12] = [
    "янв", "фев", "мар", "апр", "май", "июн", "июл", "авг", "сен", "окт", "ноя", "дек",
];
const RU_DAYS: [&str; 7] = [
    "воскресенье",
    "понедельник",
    "вторник",
    "среда",
    "четверг",
    "пятница",
    "суббота",
];
const RU_DAYS_ABBR: [&str; 7] = ["вс", "пн", "вт", "ср", "чт", "пт", "сб"];
const RU_UNITS: [&str; 4] = ["тыс.", "млн", "млрд", "трлн"];

const TR_MONTHS: [&str; 12] = [
    "Ocak", "Şubat", "Mart", "Nisan", "Mayıs", "Haziran", "Temmuz", "Ağustos", "Eylül", "Ekim",
    "Kasım", "Aralık",
];
const TR_MONTHS_ABBR: [&str; 12] = [
    "Oca", "Şub", "Mar", "Nis", "May", "Haz", "Tem", "Ağu", "Eyl", "Eki", "Kas", "Ara",
];
const TR_DAYS: [&str; 7] = [
    "Pazar",
    "Pazartesi",
    "Salı",
    "Çarşamba",
    "Perşembe",
    "Cuma",
    "Cumartesi",
];
const TR_DAYS_ABBR: [&str; 7] = ["Paz", "Pzt", "Sal", "Çar", "Per", "Cum", "Cmt"];
const TR_UNITS: [&str; 4] = ["B", "Mn", "Mr", "Tn"];

const CS_MONTHS: [&str; 12] = [
    "leden",
    "únor",
    "březen",
    "duben",
    "květen",
    "červen",
    "červenec",
    "srpen",
    "září",
    "říjen",
    "listopad",
    "prosinec",
];
const CS_MONTHS_GEN: [&str; 12] = [
    "ledna",
    "února",
    "března",
    "dubna",
    "května",
    "června",
    "července",
    "srpna",
    "září",
    "října",
    "listopadu",
    "prosince",
];
const CS_MONTHS_ABBR: [&str; 12] = [
    "led", "úno", "bře", "dub", "kvě", "čvn", "čvc", "srp", "zář", "říj", "lis", "pro",
];
const CS_DAYS: [&str; 7] = [
    "neděle",
    "pondělí",
    "úterý",
    "středa",
    "čtvrtek",
    "pátek",
    "sobota",
];
const CS_DAYS_ABBR: [&str; 7] = ["ne", "po", "út", "st", "čt", "pá", "so"];
const CS_UNITS: [&str; 4] = ["tis.", "mil.", "mld.", "bil."];

pub static INVARIANT: Culture = Culture {
    tag: "",
    language: "",
    decimal: '.',
    group: ',',
    indian_grouping: false,
    min_grouping: 1,
    currency: curr("\u{a4}", affix("\u{a4}", ""), affix("(\u{a4}", ")"), 2),
    percent: affix("", " %"),
    units: &EN_UNITS,
    date: DateLocale {
        sep: "/",
        time_sep: ":",
        order: DateOrder::Mdy,
        short_date: "MM/dd/yyyy",
        long_date: "dddd, dd MMMM yyyy",
        medium_date: "yyyy-MM-dd",
        short_time: "HH:mm",
        medium_time: "HH:mm:ss",
        long_time: "HH:mm:ss",
        month_day: "MMMM dd",
        year_month: "yyyy MMMM",
        am: "AM",
        pm: "PM",
        first_day: 0,
        vb_english_custom_names: false,
        months: &EN_MONTHS,
        months_abbr: &EN_MONTHS_ABBR,
        months_genitive: None,
        days: &EN_DAYS,
        days_abbr: &EN_DAYS_ABBR,
    },
};

pub static EN_US: Culture = Culture {
    tag: "en-US",
    language: "en",
    currency: curr("$", affix("$", ""), affix("($", ")"), 2),
    percent: affix("", "%"),
    date: DateLocale {
        short_date: "M/d/yyyy",
        long_date: "dddd, MMMM d, yyyy",
        medium_date: "dd-MMM-yy",
        short_time: "h:mm tt",
        medium_time: "hh:mm tt",
        long_time: "h:mm:ss tt",
        month_day: "MMMM d",
        year_month: "MMMM yyyy",
        ..INVARIANT.date
    },
    ..INVARIANT
};

static EN_GB: Culture = Culture {
    tag: "en-GB",
    language: "en",
    currency: curr("£", affix("£", ""), affix("-£", ""), 2),
    percent: affix("", "%"),
    date: DateLocale {
        order: DateOrder::Dmy,
        short_date: "dd/MM/yyyy",
        long_date: "dddd, d MMMM yyyy",
        medium_date: "dd-MMM-yy",
        short_time: "HH:mm",
        medium_time: "HH:mm",
        long_time: "HH:mm:ss",
        month_day: "d MMMM",
        year_month: "MMMM yyyy",
        first_day: 1,
        ..INVARIANT.date
    },
    ..INVARIANT
};

static EN_AU: Culture = Culture {
    tag: "en-AU",
    language: "en",
    currency: curr("$", affix("$", ""), affix("-$", ""), 2),
    date: DateLocale {
        order: DateOrder::Dmy,
        short_date: "d/MM/yyyy",
        long_date: "dddd, d MMMM yyyy",
        medium_date: "d MMM yy",
        short_time: "h:mm tt",
        medium_time: "h:mm tt",
        long_time: "h:mm:ss tt",
        month_day: "d MMMM",
        year_month: "MMMM yyyy",
        am: "am",
        pm: "pm",
        first_day: 1,
        ..INVARIANT.date
    },
    ..EN_US
};

static EN_CA: Culture = Culture {
    tag: "en-CA",
    language: "en",
    currency: curr("$", affix("$", ""), affix("-$", ""), 2),
    date: DateLocale {
        sep: "-",
        order: DateOrder::Ymd,
        short_date: "yyyy-MM-dd",
        long_date: "MMMM d, yyyy",
        medium_date: "d-MMM-yy",
        short_time: "h:mm tt",
        medium_time: "h:mm tt",
        long_time: "h:mm:ss tt",
        month_day: "MMMM d",
        year_month: "MMMM yyyy",
        am: "a.m.",
        pm: "p.m.",
        ..INVARIANT.date
    },
    ..EN_US
};

static EN_IN: Culture = Culture {
    tag: "en-IN",
    language: "en",
    indian_grouping: true,
    currency: curr("₹", affix("₹ ", ""), affix("₹ -", ""), 2),
    date: DateLocale {
        sep: "-",
        order: DateOrder::Dmy,
        short_date: "dd-MM-yyyy",
        long_date: "dddd d MMMM yyyy",
        medium_date: "dd-MMM-yy",
        short_time: "HH:mm",
        medium_time: "HH:mm",
        long_time: "HH:mm:ss",
        month_day: "d MMMM",
        year_month: "MMMM, yyyy",
        first_day: 1,
        ..INVARIANT.date
    },
    ..EN_US
};

static EN_IE: Culture = Culture {
    tag: "en-IE",
    language: "en",
    currency: curr("€", affix("€", ""), affix("-€", ""), 2),
    ..EN_GB
};

static EN_NZ: Culture = Culture {
    tag: "en-NZ",
    language: "en",
    ..EN_AU
};

static EN_SG: Culture = Culture {
    tag: "en-SG",
    language: "en",
    date: DateLocale {
        order: DateOrder::Dmy,
        short_date: "d/M/yyyy",
        long_date: "dddd, d MMMM yyyy",
        medium_date: "d MMM yy",
        short_time: "h:mm tt",
        medium_time: "h:mm tt",
        long_time: "h:mm:ss tt",
        ..EN_GB.date
    },
    ..EN_US
};

static EN_ZA: Culture = Culture {
    tag: "en-ZA",
    language: "en",
    currency: curr("R", affix("R", ""), affix("R-", ""), 2),
    date: DateLocale {
        order: DateOrder::Ymd,
        short_date: "yyyy/MM/dd",
        long_date: "dddd, dd MMMM yyyy",
        medium_date: "dd MMM yyyy",
        short_time: "HH:mm",
        medium_time: "HH:mm",
        long_time: "HH:mm:ss",
        first_day: 0,
        ..EN_GB.date
    },
    ..EN_GB
};

const DE_DATE: DateLocale = DateLocale {
    sep: ".",
    time_sep: ":",
    order: DateOrder::Dmy,
    short_date: "dd.MM.yyyy",
    long_date: "dddd, d. MMMM yyyy",
    medium_date: "dd.MM.yy",
    short_time: "HH:mm",
    medium_time: "HH:mm",
    long_time: "HH:mm:ss",
    month_day: "d. MMMM",
    year_month: "MMMM yyyy",
    am: "",
    pm: "",
    first_day: 1,
    vb_english_custom_names: false,
    months: &DE_MONTHS,
    months_abbr: &DE_MONTHS_ABBR,
    months_genitive: None,
    days: &DE_DAYS,
    days_abbr: &DE_DAYS_ABBR,
};

static DE_DE: Culture = Culture {
    tag: "de-DE",
    language: "de",
    decimal: ',',
    group: '.',
    indian_grouping: false,
    min_grouping: 1,
    currency: curr("€", affix("", " €"), affix("-", " €"), 2),
    percent: affix("", " %"),
    units: &DE_UNITS,
    date: DE_DATE,
};

static DE_AT: Culture = Culture {
    tag: "de-AT",
    currency: curr("€", affix("€ ", ""), affix("-€ ", ""), 2),
    ..DE_DE
};

static DE_CH: Culture = Culture {
    tag: "de-CH",
    decimal: '.',
    group: '\'',
    currency: curr("CHF", affix("CHF ", ""), affix("CHF-", ""), 2),
    percent: affix("", "%"),
    ..DE_DE
};

const FR_DATE: DateLocale = DateLocale {
    sep: "/",
    time_sep: ":",
    order: DateOrder::Dmy,
    short_date: "dd/MM/yyyy",
    long_date: "dddd d MMMM yyyy",
    medium_date: "d MMM yy",
    short_time: "HH:mm",
    medium_time: "HH:mm",
    long_time: "HH:mm:ss",
    month_day: "d MMMM",
    year_month: "MMMM yyyy",
    am: "",
    pm: "",
    first_day: 1,
    vb_english_custom_names: false,
    months: &FR_MONTHS,
    months_abbr: &FR_MONTHS_ABBR,
    months_genitive: None,
    days: &FR_DAYS,
    days_abbr: &FR_DAYS_ABBR,
};

static FR_FR: Culture = Culture {
    tag: "fr-FR",
    language: "fr",
    decimal: ',',
    group: NBSP,
    indian_grouping: false,
    min_grouping: 1,
    currency: curr("€", affix("", " €"), affix("-", " €"), 2),
    percent: affix("", " %"),
    units: &FR_UNITS,
    date: FR_DATE,
};

static FR_CA: Culture = Culture {
    tag: "fr-CA",
    currency: curr("$", affix("", " $"), affix("-", " $"), 2),
    date: DateLocale {
        sep: "-",
        order: DateOrder::Ymd,
        short_date: "yyyy-MM-dd",
        long_date: "dddd d MMMM yyyy",
        first_day: 0,
        ..FR_DATE
    },
    ..FR_FR
};

static FR_CH: Culture = Culture {
    tag: "fr-CH",
    decimal: '.',
    group: '\'',
    currency: curr("CHF", affix("CHF ", ""), affix("CHF-", ""), 2),
    percent: affix("", "%"),
    date: DateLocale {
        sep: ".",
        short_date: "dd.MM.yyyy",
        long_date: "dddd, d MMMM yyyy",
        ..FR_DATE
    },
    ..FR_FR
};

static FR_BE: Culture = Culture {
    tag: "fr-BE",
    group: '.',
    date: DateLocale {
        short_date: "d/MM/yyyy",
        ..FR_DATE
    },
    ..FR_FR
};

const ES_DATE: DateLocale = DateLocale {
    sep: "/",
    time_sep: ":",
    order: DateOrder::Dmy,
    short_date: "dd/MM/yyyy",
    long_date: "dddd, d 'de' MMMM 'de' yyyy",
    medium_date: "d MMM yy",
    short_time: "H:mm",
    medium_time: "H:mm",
    long_time: "H:mm:ss",
    month_day: "d 'de' MMMM",
    year_month: "MMMM 'de' yyyy",
    am: "",
    pm: "",
    first_day: 1,
    vb_english_custom_names: false,
    months: &ES_MONTHS,
    months_abbr: &ES_MONTHS_ABBR,
    months_genitive: None,
    days: &ES_DAYS,
    days_abbr: &ES_DAYS_ABBR,
};

static ES_ES: Culture = Culture {
    tag: "es-ES",
    language: "es",
    decimal: ',',
    group: '.',
    indian_grouping: false,
    min_grouping: 2,
    currency: curr("€", affix("", " €"), affix("-", " €"), 2),
    percent: affix("", " %"),
    units: &ES_UNITS,
    date: ES_DATE,
};

static ES_MX: Culture = Culture {
    tag: "es-MX",
    decimal: '.',
    group: ',',
    currency: curr("$", affix("$", ""), affix("-$", ""), 2),
    percent: affix("", "%"),
    date: DateLocale {
        short_time: "hh:mm tt",
        medium_time: "hh:mm tt",
        long_time: "hh:mm:ss tt",
        am: "a. m.",
        pm: "p. m.",
        first_day: 0,
        ..ES_DATE
    },
    ..ES_ES
};

static ES_AR: Culture = Culture {
    tag: "es-AR",
    currency: curr("$", affix("$ ", ""), affix("-$ ", ""), 2),
    date: DateLocale {
        short_date: "d/M/yyyy",
        first_day: 0,
        ..ES_DATE
    },
    ..ES_ES
};

static ES_CO: Culture = Culture {
    tag: "es-CO",
    currency: curr("$", affix("$ ", ""), affix("-$ ", ""), 2),
    date: DateLocale {
        short_date: "d/MM/yyyy",
        short_time: "h:mm tt",
        medium_time: "h:mm tt",
        long_time: "h:mm:ss tt",
        am: "a. m.",
        pm: "p. m.",
        first_day: 0,
        ..ES_DATE
    },
    ..ES_ES
};

static ES_CL: Culture = Culture {
    tag: "es-CL",
    currency: curr("$", affix("$", ""), affix("-$", ""), 0),
    date: DateLocale {
        sep: "-",
        short_date: "dd-MM-yyyy",
        ..ES_DATE
    },
    ..ES_ES
};

static IT_IT: Culture = Culture {
    tag: "it-IT",
    language: "it",
    decimal: ',',
    group: '.',
    indian_grouping: false,
    min_grouping: 2,
    currency: curr("€", affix("€ ", ""), affix("-€ ", ""), 2),
    percent: affix("", "%"),
    units: &IT_UNITS,
    date: DateLocale {
        sep: "/",
        time_sep: ":",
        order: DateOrder::Dmy,
        short_date: "dd/MM/yyyy",
        long_date: "dddd d MMMM yyyy",
        medium_date: "d MMM yy",
        short_time: "HH:mm",
        medium_time: "HH:mm",
        long_time: "HH:mm:ss",
        month_day: "d MMMM",
        year_month: "MMMM yyyy",
        am: "",
        pm: "",
        first_day: 1,
        vb_english_custom_names: false,
        months: &IT_MONTHS,
        months_abbr: &IT_MONTHS_ABBR,
        months_genitive: None,
        days: &IT_DAYS,
        days_abbr: &IT_DAYS_ABBR,
    },
};

static IT_CH: Culture = Culture {
    tag: "it-CH",
    decimal: '.',
    group: '\'',
    min_grouping: 1,
    currency: curr("CHF", affix("CHF ", ""), affix("CHF-", ""), 2),
    date: DateLocale {
        sep: ".",
        short_date: "dd.MM.yyyy",
        long_date: "dddd, d MMMM yyyy",
        ..IT_IT.date
    },
    ..IT_IT
};

static NL_NL: Culture = Culture {
    tag: "nl-NL",
    language: "nl",
    decimal: ',',
    group: '.',
    indian_grouping: false,
    min_grouping: 1,
    currency: curr("€", affix("€ ", ""), affix("€ -", ""), 2),
    percent: affix("", "%"),
    units: &NL_UNITS,
    date: DateLocale {
        sep: "-",
        time_sep: ":",
        order: DateOrder::Dmy,
        short_date: "d-M-yyyy",
        long_date: "dddd d MMMM yyyy",
        medium_date: "d MMM yy",
        short_time: "HH:mm",
        medium_time: "HH:mm",
        long_time: "HH:mm:ss",
        month_day: "d MMMM",
        year_month: "MMMM yyyy",
        am: "",
        pm: "",
        first_day: 1,
        vb_english_custom_names: false,
        months: &NL_MONTHS,
        months_abbr: &NL_MONTHS_ABBR,
        months_genitive: None,
        days: &NL_DAYS,
        days_abbr: &NL_DAYS_ABBR,
    },
};

static NL_BE: Culture = Culture {
    tag: "nl-BE",
    currency: curr("€", affix("€ ", ""), affix("-€ ", ""), 2),
    date: DateLocale {
        sep: "/",
        short_date: "d/MM/yyyy",
        ..NL_NL.date
    },
    ..NL_NL
};

static PT_BR: Culture = Culture {
    tag: "pt-BR",
    language: "pt",
    decimal: ',',
    group: '.',
    indian_grouping: false,
    min_grouping: 1,
    currency: curr("R$", affix("R$ ", ""), affix("-R$ ", ""), 2),
    percent: affix("", "%"),
    units: &PT_UNITS,
    date: DateLocale {
        sep: "/",
        time_sep: ":",
        order: DateOrder::Dmy,
        short_date: "dd/MM/yyyy",
        long_date: "dddd, d 'de' MMMM 'de' yyyy",
        medium_date: "d MMM yy",
        short_time: "HH:mm",
        medium_time: "HH:mm",
        long_time: "HH:mm:ss",
        month_day: "d 'de' MMMM",
        year_month: "MMMM 'de' yyyy",
        am: "",
        pm: "",
        first_day: 0,
        vb_english_custom_names: false,
        months: &PT_MONTHS,
        months_abbr: &PT_MONTHS_ABBR,
        months_genitive: None,
        days: &PT_DAYS,
        days_abbr: &PT_DAYS_ABBR,
    },
};

static PT_PT: Culture = Culture {
    tag: "pt-PT",
    group: NBSP,
    min_grouping: 2,
    currency: curr("€", affix("", " €"), affix("-", " €"), 2),
    date: DateLocale {
        first_day: 1,
        ..PT_BR.date
    },
    ..PT_BR
};

static SV_SE: Culture = Culture {
    tag: "sv-SE",
    language: "sv",
    decimal: ',',
    group: NBSP,
    indian_grouping: false,
    min_grouping: 1,
    currency: curr("kr", affix("", " kr"), affix("-", " kr"), 2),
    percent: affix("", " %"),
    units: &SV_UNITS,
    date: DateLocale {
        sep: "-",
        time_sep: ":",
        order: DateOrder::Ymd,
        short_date: "yyyy-MM-dd",
        long_date: "'den 'd MMMM yyyy",
        medium_date: "d MMM yy",
        short_time: "HH:mm",
        medium_time: "HH:mm",
        long_time: "HH:mm:ss",
        month_day: "d MMMM",
        year_month: "MMMM yyyy",
        am: "",
        pm: "",
        first_day: 1,
        vb_english_custom_names: false,
        months: &SV_MONTHS,
        months_abbr: &SV_MONTHS_ABBR,
        months_genitive: None,
        days: &SV_DAYS,
        days_abbr: &SV_DAYS_ABBR,
    },
};

static DA_DK: Culture = Culture {
    tag: "da-DK",
    language: "da",
    decimal: ',',
    group: '.',
    indian_grouping: false,
    min_grouping: 1,
    currency: curr("kr.", affix("", " kr."), affix("-", " kr."), 2),
    percent: affix("", " %"),
    units: &DA_UNITS,
    date: DateLocale {
        sep: "-",
        time_sep: ":",
        order: DateOrder::Dmy,
        short_date: "dd-MM-yyyy",
        long_date: "dddd 'den' d. MMMM yyyy",
        medium_date: "dd-MMM-yy",
        short_time: "HH:mm",
        medium_time: "HH:mm",
        long_time: "HH:mm:ss",
        month_day: "d. MMMM",
        year_month: "MMMM yyyy",
        am: "",
        pm: "",
        first_day: 1,
        vb_english_custom_names: false,
        months: &DA_MONTHS,
        months_abbr: &DA_MONTHS_ABBR,
        months_genitive: None,
        days: &DA_DAYS,
        days_abbr: &DA_DAYS_ABBR,
    },
};

static NB_NO: Culture = Culture {
    tag: "nb-NO",
    language: "nb",
    decimal: ',',
    group: NBSP,
    indian_grouping: false,
    min_grouping: 1,
    currency: curr("kr", affix("kr ", ""), affix("kr -", ""), 2),
    percent: affix("", " %"),
    units: &NB_UNITS,
    date: DateLocale {
        sep: ".",
        time_sep: ":",
        order: DateOrder::Dmy,
        short_date: "dd.MM.yyyy",
        long_date: "dddd d. MMMM yyyy",
        medium_date: "d. MMM yy",
        short_time: "HH:mm",
        medium_time: "HH:mm",
        long_time: "HH:mm:ss",
        month_day: "d. MMMM",
        year_month: "MMMM yyyy",
        am: "",
        pm: "",
        first_day: 1,
        vb_english_custom_names: false,
        months: &NB_MONTHS,
        months_abbr: &NB_MONTHS_ABBR,
        months_genitive: None,
        days: &DA_DAYS,
        days_abbr: &DA_DAYS_ABBR,
    },
};

static FI_FI: Culture = Culture {
    tag: "fi-FI",
    language: "fi",
    decimal: ',',
    group: NBSP,
    indian_grouping: false,
    min_grouping: 1,
    currency: curr("€", affix("", " €"), affix("-", " €"), 2),
    percent: affix("", " %"),
    units: &FI_UNITS,
    date: DateLocale {
        sep: ".",
        time_sep: ".",
        order: DateOrder::Dmy,
        short_date: "d.M.yyyy",
        long_date: "dddd d. MMMM yyyy",
        medium_date: "d.M.yy",
        short_time: "H:mm",
        medium_time: "H:mm",
        long_time: "H:mm:ss",
        month_day: "d. MMMM",
        year_month: "MMMM yyyy",
        am: "ap.",
        pm: "ip.",
        first_day: 1,
        vb_english_custom_names: false,
        months: &FI_MONTHS,
        months_abbr: &FI_MONTHS_ABBR,
        months_genitive: Some(&FI_MONTHS_GEN),
        days: &FI_DAYS,
        days_abbr: &FI_DAYS_ABBR,
    },
};

static PL_PL: Culture = Culture {
    tag: "pl-PL",
    language: "pl",
    decimal: ',',
    group: NBSP,
    indian_grouping: false,
    min_grouping: 2,
    currency: curr("zł", affix("", " zł"), affix("-", " zł"), 2),
    percent: affix("", "%"),
    units: &PL_UNITS,
    date: DateLocale {
        sep: ".",
        time_sep: ":",
        order: DateOrder::Dmy,
        short_date: "dd.MM.yyyy",
        long_date: "dddd, d MMMM yyyy",
        medium_date: "d MMM yy",
        short_time: "HH:mm",
        medium_time: "HH:mm",
        long_time: "HH:mm:ss",
        month_day: "d MMMM",
        year_month: "MMMM yyyy",
        am: "",
        pm: "",
        first_day: 1,
        vb_english_custom_names: false,
        months: &PL_MONTHS,
        months_abbr: &PL_MONTHS_ABBR,
        months_genitive: Some(&PL_MONTHS_GEN),
        days: &PL_DAYS,
        days_abbr: &PL_DAYS_ABBR,
    },
};

static RU_RU: Culture = Culture {
    tag: "ru-RU",
    language: "ru",
    decimal: ',',
    group: NBSP,
    indian_grouping: false,
    min_grouping: 1,
    currency: curr("₽", affix("", " ₽"), affix("-", " ₽"), 2),
    percent: affix("", "%"),
    units: &RU_UNITS,
    date: DateLocale {
        sep: ".",
        time_sep: ":",
        order: DateOrder::Dmy,
        short_date: "dd.MM.yyyy",
        long_date: "d MMMM yyyy 'г.'",
        medium_date: "d MMM yy",
        short_time: "H:mm",
        medium_time: "H:mm",
        long_time: "H:mm:ss",
        month_day: "d MMMM",
        year_month: "MMMM yyyy",
        am: "",
        pm: "",
        first_day: 1,
        vb_english_custom_names: false,
        months: &RU_MONTHS,
        months_abbr: &RU_MONTHS_ABBR,
        months_genitive: Some(&RU_MONTHS_GEN),
        days: &RU_DAYS,
        days_abbr: &RU_DAYS_ABBR,
    },
};

static CS_CZ: Culture = Culture {
    tag: "cs-CZ",
    language: "cs",
    decimal: ',',
    group: NBSP,
    indian_grouping: false,
    min_grouping: 1,
    currency: curr("Kč", affix("", " Kč"), affix("-", " Kč"), 2),
    percent: affix("", " %"),
    units: &CS_UNITS,
    date: DateLocale {
        sep: ".",
        time_sep: ":",
        order: DateOrder::Dmy,
        short_date: "dd.MM.yyyy",
        long_date: "dddd d. MMMM yyyy",
        medium_date: "d. M. yy",
        short_time: "H:mm",
        medium_time: "H:mm",
        long_time: "H:mm:ss",
        month_day: "d. MMMM",
        year_month: "MMMM yyyy",
        am: "dop.",
        pm: "odp.",
        first_day: 1,
        vb_english_custom_names: false,
        months: &CS_MONTHS,
        months_abbr: &CS_MONTHS_ABBR,
        months_genitive: Some(&CS_MONTHS_GEN),
        days: &CS_DAYS,
        days_abbr: &CS_DAYS_ABBR,
    },
};

static JA_JP: Culture = Culture {
    tag: "ja-JP",
    language: "ja",
    decimal: '.',
    group: ',',
    indian_grouping: false,
    min_grouping: 1,
    currency: curr("¥", affix("¥", ""), affix("-¥", ""), 0),
    percent: affix("", "%"),
    units: &JA_UNITS,
    date: DateLocale {
        sep: "/",
        time_sep: ":",
        order: DateOrder::Ymd,
        short_date: "yyyy/MM/dd",
        long_date: "yyyy'年'M'月'd'日'",
        medium_date: "yy/MM/dd",
        short_time: "H:mm",
        medium_time: "H:mm",
        long_time: "H:mm:ss",
        month_day: "M'月'd'日'",
        year_month: "yyyy'年'M'月'",
        am: "午前",
        pm: "午後",
        first_day: 0,
        vb_english_custom_names: true,
        months: &JA_MONTHS,
        months_abbr: &JA_MONTHS,
        months_genitive: None,
        days: &JA_DAYS,
        days_abbr: &JA_DAYS_ABBR,
    },
};

static ZH_CN: Culture = Culture {
    tag: "zh-CN",
    language: "zh",
    decimal: '.',
    group: ',',
    indian_grouping: false,
    min_grouping: 1,
    currency: curr_pq("¥", affix("¥", ""), affix("¥-", ""), affix("-¥", ""), 2),
    percent: affix("", "%"),
    units: &ZH_CN_UNITS,
    date: DateLocale {
        sep: "/",
        time_sep: ":",
        order: DateOrder::Ymd,
        short_date: "yyyy/M/d",
        long_date: "yyyy'年'M'月'd'日'",
        medium_date: "yy/M/d",
        short_time: "HH:mm",
        medium_time: "HH:mm",
        long_time: "HH:mm:ss",
        month_day: "M'月'd'日'",
        year_month: "yyyy'年'M'月'",
        am: "上午",
        pm: "下午",
        first_day: 1,
        vb_english_custom_names: true,
        months: &ZH_MONTHS,
        months_abbr: &ZH_MONTHS_ABBR,
        months_genitive: None,
        days: &ZH_DAYS,
        days_abbr: &ZH_DAYS_ABBR,
    },
};

static ZH_TW: Culture = Culture {
    tag: "zh-TW",
    currency: curr("NT$", affix("NT$", ""), affix("-NT$", ""), 2),
    units: &ZH_TW_UNITS,
    date: DateLocale {
        short_time: "tt hh:mm",
        medium_time: "tt hh:mm",
        long_time: "tt hh:mm:ss",
        first_day: 0,
        ..ZH_CN.date
    },
    ..ZH_CN
};

static KO_KR: Culture = Culture {
    tag: "ko-KR",
    language: "ko",
    decimal: '.',
    group: ',',
    indian_grouping: false,
    min_grouping: 1,
    currency: curr("₩", affix("₩", ""), affix("-₩", ""), 0),
    percent: affix("", "%"),
    units: &KO_UNITS,
    date: DateLocale {
        sep: "-",
        time_sep: ":",
        order: DateOrder::Ymd,
        short_date: "yyyy-MM-dd",
        long_date: "yyyy'년' M'월' d'일' dddd",
        medium_date: "yy-MM-dd",
        short_time: "tt h:mm",
        medium_time: "tt h:mm",
        long_time: "tt h:mm:ss",
        month_day: "M'월' d'일'",
        year_month: "yyyy'년' M'월'",
        am: "오전",
        pm: "오후",
        first_day: 0,
        vb_english_custom_names: true,
        months: &KO_MONTHS,
        months_abbr: &KO_MONTHS,
        months_genitive: None,
        days: &KO_DAYS,
        days_abbr: &KO_DAYS_ABBR,
    },
};

static TR_TR: Culture = Culture {
    tag: "tr-TR",
    language: "tr",
    decimal: ',',
    group: '.',
    indian_grouping: false,
    min_grouping: 1,
    currency: curr("₺", affix("₺", ""), affix("-₺", ""), 2),
    percent: affix("%", ""),
    units: &TR_UNITS,
    date: DateLocale {
        sep: ".",
        time_sep: ":",
        order: DateOrder::Dmy,
        short_date: "dd.MM.yyyy",
        long_date: "d MMMM yyyy dddd",
        medium_date: "d MMM yy",
        short_time: "HH:mm",
        medium_time: "HH:mm",
        long_time: "HH:mm:ss",
        month_day: "d MMMM",
        year_month: "MMMM yyyy",
        am: "ÖÖ",
        pm: "ÖS",
        first_day: 1,
        vb_english_custom_names: false,
        months: &TR_MONTHS,
        months_abbr: &TR_MONTHS_ABBR,
        months_genitive: None,
        days: &TR_DAYS,
        days_abbr: &TR_DAYS_ABBR,
    },
};

pub static ALL: &[&Culture] = &[
    &EN_US, &EN_GB, &EN_AU, &EN_CA, &EN_IN, &EN_IE, &EN_NZ, &EN_SG, &EN_ZA, &DE_DE, &DE_AT, &DE_CH,
    &FR_FR, &FR_CA, &FR_CH, &FR_BE, &ES_ES, &ES_MX, &ES_AR, &ES_CO, &ES_CL, &IT_IT, &IT_CH, &NL_NL,
    &NL_BE, &PT_BR, &PT_PT, &SV_SE, &DA_DK, &NB_NO, &FI_FI, &PL_PL, &RU_RU, &CS_CZ, &JA_JP, &ZH_CN,
    &ZH_TW, &KO_KR, &TR_TR,
];

fn normalize_tag(tag: &str) -> String {
    tag.trim().replace('_', "-").to_ascii_lowercase()
}

pub(crate) fn find(tag: &str) -> Option<&'static Culture> {
    let norm = normalize_tag(tag);
    if norm.is_empty() || norm == "iv" || norm == "invariant" {
        return Some(&INVARIANT);
    }
    let aliased = match norm.as_str() {
        "no" | "nn" | "nn-no" => "nb-no",
        "zh-hans" | "zh-chs" | "zh-sg" => "zh-cn",
        "zh-hant" | "zh-cht" | "zh-hk" | "zh-mo" => "zh-tw",
        "es-419" => "es-mx",
        other => other,
    };
    if let Some(c) = ALL
        .iter()
        .copied()
        .find(|c| c.tag.eq_ignore_ascii_case(aliased))
    {
        return Some(c);
    }
    let lang = aliased.split('-').next()?;
    ALL.iter()
        .copied()
        .find(|c| c.language.eq_ignore_ascii_case(lang))
}
