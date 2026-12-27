//! The amounts a task's words give, in figures or in words, to tell whether
//! two tasks worded alike are the same one.
//!
//! [`numbers::spoken_to_digits`] writes a number as digits only when it is
//! sure of it, since a wrong change is worse than none. Here it is the other
//! way round: an amount not seen would move a tick to another task, and one
//! seen where there is none only leaves a tick behind. So whatever may be a
//! number counts as one ("한 장", "이틀", "오십도", "삼백"), apart from the
//! common words that only look like it ([`WORDS`]).

use super::super::numbers;
use super::{figures_at, plainly_figured};

/// A number and what it counts ("2" of "장"), as far as that is known: ""
/// when nothing is said, [`OTHER`] when it is and is not known.
type Amount = (String, String);

/// The unit of a figure with letters written onto it that are no known unit
/// ("3필지"): not one of the known ones, whichever it is.
const OTHER: &str = "?";

/// What is counted, besides the units [`numbers`] knows.
const COUNTED: &[&str] = &[
    "짝", "칸", "줄", "켤레", "세트", "박스", "통", "포", "벌", "채", "자루", "판", "롤", "단",
    "묶음", "팀", "집", "차례", "건", "쌍", "병", "봉", "주", "해", "틀", "면", "겹", "톤", "바퀴",
    "사람", "자리", "나절", "구", "등", "말", "방",
];

/// The same, where they would make too many words of their own written onto
/// a number in words ("사각", "일부", "구매"): only after figures, or in a
/// word after the number's.
const COUNTED_APART: &[&str] = &["각", "부", "매", "인치"];

/// Units that say the same of a number.
const SAME: &[&[&str]] = &[
    &["곳", "군데"],
    &["명", "사람"],
    &["개월", "달"],
    &["주", "주일"],
    &["차", "번째"],
    &["회", "차례"],
    &["장", "매"],
    &["쪽", "페이지"],
    &["방", "개"],
    &["등", "개"],
    &["m", "미터"],
    &["mm", "밀리미터", "밀리"],
    &["cm", "센티미터", "센티", "센치"],
    &["km", "킬로미터", "킬로", "키로"],
    &["kg", "킬로그램", "킬로", "키로"],
    &["g", "그램"],
    &["l", "리터"],
    &["t", "톤"],
];

/// What "2분" is followed by when it is two people and not two minutes.
const OF_PEOPLE: &[&str] = &[
    "께", "이서", "초대", "방문", "참석", "모시", "모셔", "오시", "동행",
];

/// Common words that begin like a number and are none.
const WORDS: &[&str] = &[
    "이사",
    "사이",
    "조사",
    "구조",
    "천사",
    "이조",
    "사조",
    "이번",
    "이동",
    "이분",
    "이건",
    "이대로",
    "이면",
    "이해",
    "이집",
    "이달",
    "일시",
    "일단",
    "일대",
    "일면",
    "사장",
    "사면",
    "사건",
    "사회",
    "사포",
    "사통",
    "사람",
    "사해",
    "구분",
    "구면",
    "구통",
    "구단",
    "구매",
    "조명",
    "조회",
    "조건",
    "조차",
    "조도",
    "천장",
    "천만에",
    "만일",
    "오차",
    "오해",
    "오면",
    "육면",
    "팔면",
    "백화",
    "백면",
    "세대",
    "세면",
    "세단",
    "세차",
    "세집",
    "네트",
    "한판",
    "열차",
    "열통",
    "여러분",
    "몇몇",
    "반대",
    "반장",
    "석면",
    "한동안",
    "한도",
    "구배",
    "백시멘트",
    "천판",
    "한구석",
    "열등",
    "이말",
    "네말",
    "일말",
    "두말없",
    "두말할",
    "한말씀",
    "한방",
    "사방",
    "일방",
    "이방",
    "오방",
    "백방",
    "만방",
];

/// Days counted in words of their own.
const DAYS: &[(&str, &str)] = &[
    ("하루", "1"),
    ("이틀", "2"),
    ("사흘", "3"),
    ("나흘", "4"),
    ("닷새", "5"),
    ("엿새", "6"),
    ("이레", "7"),
    ("여드레", "8"),
    ("아흐레", "9"),
    ("열흘", "10"),
    ("보름", "15"),
];

/// Numbers that are not exact, whatever they are written onto.
const ROUGH: &[&str] = &[
    "한두",
    "두세",
    "두서너",
    "두어",
    "서너",
    "너댓",
    "너덧",
    "네댓",
    "네다섯",
    "대여섯",
    "예닐곱",
    "일고여덟",
    "엳아홉",
    "몇",
    "며칠",
    "여러",
    "수십",
    "수백",
    "수천",
    "수만",
    "절반",
    "열댓",
    "여남은",
];

/// Numbers that stand alone, with a particle at most.
const ALONE: &[(&str, &str)] = &[
    ("하나", "1"),
    ("둘", "2"),
    ("셋", "3"),
    ("넷", "4"),
    ("첫", "1"),
    ("반", "반"),
];

/// Numbers said this way only before what they count ("석 장", "넉 달").
const BEFORE_A_UNIT: &[(&str, &str)] = &[("석", "3"), ("넉", "4"), ("반", "반"), ("첫", "1")];

const ENGLISH: &[(&str, &str)] = &[
    ("one", "1"),
    ("two", "2"),
    ("three", "3"),
    ("four", "4"),
    ("five", "5"),
    ("six", "6"),
    ("seven", "7"),
    ("eight", "8"),
    ("nine", "9"),
    ("ten", "10"),
    ("eleven", "11"),
    ("twelve", "12"),
    ("dozen", "12"),
    ("fifteen", "15"),
    ("twenty", "20"),
    ("thirty", "30"),
    ("fifty", "50"),
    ("hundred", "100"),
    ("thousand", "1000"),
    ("half", "half"),
    ("couple", "couple"),
    ("several", "several"),
    ("few", "few"),
];

/// The amounts `text` gives.
fn amounts(text: &str) -> Vec<Amount> {
    let text = plainly_figured(text);
    let mut found: Vec<Amount> = figures_at(&text)
        .into_iter()
        .map(|(figure, end)| {
            let (figure, rest) = tens_counted(figure, &text[end..]);
            // "10여 장", as "십여 장".
            amount(figure, figure_unit(rest.strip_prefix('여').unwrap_or(rest)))
        })
        .collect();
    let mut rest = text.as_str();
    while let Some(start) = rest.find(char::is_alphanumeric) {
        rest = &rest[start..];
        let end = rest
            .find(|c: char| !c.is_alphanumeric())
            .unwrap_or(rest.len());
        found.extend(in_word(&rest[..end], &rest[end..]));
        rest = &rest[end..];
    }
    found
}

/// A figure with the tens, hundreds and thousands written after it counted
/// in, and what follows them: "3천만" is "3,000만".
fn tens_counted(figure: String, text: &str) -> (String, &str) {
    let mut rest = text;
    let Ok(mut value) = figure.parse::<f64>() else {
        return (figure, rest);
    };
    for place in places(text).chars() {
        value *= match place {
            '십' => 10.0,
            '백' => 100.0,
            '천' => 1000.0,
            _ => break,
        };
        rest = rest.trim_start().strip_prefix(place).unwrap_or(rest);
    }
    if rest.len() == text.len() {
        (figure, rest)
    } else {
        (value.to_string(), rest)
    }
}

/// A number of `unit`. A percentage is the same however it is written.
fn amount(value: String, unit: String) -> Amount {
    match unit.as_str() {
        "퍼센트" | "프로" => (value + "%", String::new()),
        _ => (value, unit),
    }
}

/// The amounts a word starts with, `next` being what comes after it.
fn in_word(word: &str, next: &str) -> Vec<Amount> {
    let one = |value: &str, unit: String| vec![amount(value.to_string(), unit)];
    let lower = word.to_lowercase();
    if let Some((_, value)) = ENGLISH.iter().find(|(w, _)| *w == lower) {
        return one(value, String::new());
    }
    if let Some((_, value)) = DAYS.iter().find(|(w, _)| word.starts_with(w)) {
        return one(value, "일".to_string());
    }
    if word.starts_with("반값") {
        return one("50", "프로".to_string());
    }
    let begins_a_word = WORDS.iter().any(|w| word.starts_with(w));
    if let Some(rough) = ROUGH.iter().find(|w| word.starts_with(**w)) {
        if begins_a_word {
            return Vec::new();
        }
        return one(rough, after(&word[rough.len()..], next));
    }
    for (number, value) in ALONE {
        if let Some(rest) = word.strip_prefix(number) {
            if rest.is_empty() || numbers::is_particle(rest) {
                return one(value, after(rest, next));
            }
        }
    }
    let counted = |rest: &str| !after(rest, next).is_empty();
    for (number, value) in BEFORE_A_UNIT {
        if let Some(rest) = word.strip_prefix(number) {
            if counted(rest) {
                return one(value, after(rest, next));
            }
        }
    }
    let letters: Vec<char> = word.chars().collect();
    let tail = |n: usize| letters[n..].iter().collect::<String>();
    if let Some((value, n)) = numbers::native_prefix(&letters) {
        let rest = tail(n);
        // "두 …" is a number whatever it counts; "두…" only before a unit.
        if rest.is_empty() || (!begins_a_word && (n > 1 || counted(&rest))) {
            // Minutes are counted the other way ("이 분"): these are people.
            let unit = match after(&rest, next) {
                unit if unit == "분" => "명".to_string(),
                unit => unit,
            };
            return one(&value.to_string(), unit);
        }
    }
    let n = letters.iter().take_while(|&&c| numbers::is_sino(c)).count();
    if n == 0 {
        return Vec::new();
    }
    let (run, mut rest) = (&letters[..n], tail(n));
    // "십여 장": some more than ten of them.
    if "십백천만".contains(run[n - 1]) {
        rest = rest.strip_prefix('여').map(str::to_string).unwrap_or(rest);
    }
    let value = numbers::sino_value(run);
    // A number may begin with the letters of such a word ("천사백").
    if WORDS.contains(&word) || (begins_a_word && (n == 1 || value.is_none())) {
        return Vec::new();
    }
    // One letter is a word as often ("이", "일", "사"), and the letters of a
    // unit may be a number's too ("이만", "삼조").
    if n == 1 && !counted(&rest) && !(rest.is_empty() && "삼오육십백천만억".contains(run[0]))
    {
        return Vec::new();
    }
    if value.is_none() {
        return one(&run.iter().collect::<String>(), after(&rest, next));
    }
    // As it is written in figures: "삼천만" is "3,000만".
    let mut parts = Vec::new();
    let mut part: Vec<char> = Vec::new();
    for &c in run {
        if "만억조".contains(c) {
            let count = numbers::sino_value(&part).filter(|&v| v > 0).unwrap_or(1);
            parts.push((count.to_string(), c.to_string()));
            part.clear();
        } else {
            part.push(c);
        }
    }
    if let Some(count) = numbers::sino_value(&part) {
        parts.push((count.to_string(), after(&rest, next)));
    }
    parts
}

/// What a number in words counts: written onto it, or the start of the next
/// word.
fn after(rest: &str, next: &str) -> String {
    let found = if rest.is_empty() {
        unit(next, true)
    } else {
        unit(rest, false)
    };
    found.unwrap_or_default()
}

/// What a figure counts, `text` being what comes after it.
fn figure_unit(text: &str) -> String {
    let latin: String = text.chars().take_while(char::is_ascii_alphabetic).collect();
    if !latin.is_empty() {
        return latin.to_lowercase();
    }
    let onto: String = text.chars().take_while(|c| c.is_alphanumeric()).collect();
    let people = onto
        .strip_prefix("인")
        .is_some_and(|rest| numbers::ends_a_unit("인", rest) || rest.starts_with('용'))
        || onto.strip_prefix("분").is_some_and(|rest| {
            let what = if rest.is_empty() {
                text[onto.len()..].trim_start()
            } else {
                rest
            };
            OF_PEOPLE.iter().any(|of| what.starts_with(of))
        });
    if people {
        return "명".to_string();
    }
    // "2 mm": only a unit known, not any word that follows.
    let latin: String = text
        .trim_start()
        .chars()
        .take_while(char::is_ascii_alphabetic)
        .collect::<String>()
        .to_lowercase();
    if SAME.iter().any(|units| units.contains(&latin.as_str())) {
        return latin;
    }
    unit(text, true).unwrap_or_else(|| {
        if onto.is_empty() || numbers::is_particle(&onto) {
            String::new()
        } else {
            OTHER.to_string()
        }
    })
}

/// The unit `text` starts with, if it does with one, those of
/// [`COUNTED_APART`] too when `apart`. In a word of its own, one letter is a
/// unit only when it is that word ("2 장을"), not where a longer one begins
/// ("600 주문", "1203 도면").
fn unit(text: &str, apart: bool) -> Option<String> {
    let places = places(text);
    if !places.is_empty() {
        return Some(places);
    }
    let word = text.trim_start();
    let spaced = word.len() < text.len();
    let end = word
        .find(|c: char| !c.is_alphanumeric())
        .unwrap_or(word.len());
    let word = &word[..end];
    let more = if apart { COUNTED_APART } else { &[] };
    let unit = numbers::unit_words()
        .chain(COUNTED.iter().chain(more).copied())
        .filter(|unit| word.starts_with(unit))
        .max_by_key(|unit| unit.len())?;
    let rest = &word[unit.len()..];
    let whole = !spaced || unit.chars().nth(1).is_some() || numbers::ends_a_unit(unit, rest);
    whole.then(|| unit.to_string())
}

/// The whole of the places a figure is in ("천만" of "3천만원" and of
/// "3천 만 원"), by the rule of [`unit`]; "" when it is in none.
fn places(text: &str) -> String {
    let word = text.trim_start();
    let run: String = word
        .chars()
        .take_while(|&c| "십백천만억조".contains(c))
        .collect();
    let after = &word[run.len()..];
    let end = after
        .find(|c: char| !c.is_alphanumeric())
        .unwrap_or(after.len());
    let rest = &after[..end];
    let spaced = word.len() < text.len();
    if run.is_empty() || (spaced && !rest.starts_with('원') && !numbers::ends_a_unit(&run, rest)) {
        String::new()
    } else if rest.is_empty() {
        run + &places(after)
    } else {
        run
    }
}

/// Whether two amounts are the same one, as far as is known: the number, and
/// what it counts unless only one says so.
fn same(one: &Amount, other: &Amount) -> bool {
    let (a, b) = (one.1.as_str(), other.1.as_str());
    one.0 == other.0
        && (a == b
            || a.is_empty()
            || b.is_empty()
            || SAME
                .iter()
                .any(|units| units.contains(&a) && units.contains(&b)))
}

/// How many amounts each of two lists has and the other has not.
fn unshared(one: &[Amount], other: &[Amount]) -> (usize, usize) {
    let (mut one, mut other) = (one.to_vec(), other.to_vec());
    // Those worded alike first: they are not left for another's sake.
    let alike: [fn(&Amount, &Amount) -> bool; 2] = [|a, b| a == b, same];
    for alike in alike {
        one.retain(|amount| match other.iter().position(|o| alike(amount, o)) {
            Some(at) => {
                other.remove(at);
                false
            }
            None => true,
        });
    }
    (one.len(), other.len())
}

/// Whether `new` is about another amount than a task told as each of
/// `worded`, the user's words and the ones they were written over. An amount
/// only one side gives was left out or added, not changed. Left out by the
/// user, it still tells the two apart, unless they gave `new`'s own.
pub(super) fn another_amount(worded: &[&str], new: &str) -> bool {
    let new = amounts(new);
    let apart: Vec<(usize, usize)> = worded
        .iter()
        .map(|text| unshared(&amounts(text), &new))
        .collect();
    !apart.contains(&(0, 0)) && apart.iter().any(|&(old, new)| old > 0 && new > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_amount_is_told_in_figures_or_in_words() {
        for (text, want) in [
            ("도면 한 장", "1장"),
            ("도면 네장을", "4장"),
            ("도면 두 장", "2장"),
            ("문 두 짝으로", "2짝"),
            ("다섯 상자", "5"),
            ("석 달 뒤", "3달"),
            ("한 시간 반", "1시간 반"),
            ("이틀 뒤", "2일"),
            ("오십도", "50도"),
            ("이 층", "2층"),
            ("계약금 삼백", "300"),
            ("계약금 삼천만", "3000만"),
            ("계약금 천사백", "1400"),
            ("삼사 일", "삼사일"),
            ("두세 군데", "두세군데"),
            ("two drawings", "2"),
            ("3,000만원", "3000만"),
            ("할인 10 % 확인", "10%"),
            ("-5도", "-5도"),
            ("10M 배선", "10m"),
            // Words that begin like a number.
            ("이사 조사 사이 구조 조명 천장 오늘 일정", ""),
            ("이번 주 세탁실 두께 한빛 만나기 사진", ""),
            ("일요일 오전 석고보드 구배 천판 네트워크", ""),
            ("이말 전하기 사방 한방병원 일방 한구석 한말씀", ""),
            // A unit is not the start of a longer word after the number.
            ("타일 600 주문하기", "600"),
            ("101-1203 도면", "101-1203"),
            ("견적 3 개선 3 장소", "3 3"),
            ("도면 3 장을 두 장짜리", "3장 2장"),
            ("세 달간", "3달"),
            ("2 층부터", "2층"),
            ("고객 두 분", "2명"),
            ("고객 2분께 2분 전 30분", "2명 2분 30분"),
            ("3필지 3까지", "3? 3"),
        ] {
            let told: Vec<String> = amounts(text)
                .into_iter()
                .map(|(value, unit)| value + &unit)
                .collect();
            assert_eq!(told.join(" "), want, "{text}");
        }
    }

    #[test]
    fn an_amount_left_out_is_not_another_one() {
        for (old, new, another) in [
            ("도면 네 장", "도면 2장", true),
            ("도면 이틀 뒤", "도면 3일 뒤", true),
            ("타일 십여 장 주문", "타일을 30장 주문", true),
            ("타일 백여 장 주문", "타일을 30장 주문", true),
            ("온도 오십도", "온도 40도", true),
            ("계약금 삼백", "계약금 500만 원", true),
            ("타일 두세 군데", "타일 5군데", true),
            ("도면 2장 3일에", "도면 3장", true),
            ("도면 한 장", "도면", false),
            ("도면", "도면 한 장", false),
            ("도면 한 장", "도면 1장", false),
            ("도면 2장 3일에", "도면 2장", false),
        ] {
            assert_eq!(another_amount(&[old], new), another, "{old} / {new}");
            assert_eq!(another_amount(&[new], old), another, "{new} / {old}");
        }
    }

    /// The same number said with another word for its unit, or without it, is
    /// the same amount.
    #[test]
    fn a_unit_worded_another_way_is_the_same_amount() {
        for (one, other) in [
            ("타일 3곳 보수", "타일 3군데 보수"),
            ("타일 세 곳 보수", "타일 3군데 보수"),
            ("고객 2명 초대하기", "고객 2인 초대하기"),
            ("고객 2명 초대하기", "고객 2분 초대하기"),
            ("고객 두 명 초대하기", "고객 두 분께 초대장 보내기"),
            ("고객 12명 초대하기", "고객 열두 분 초대하기"),
            ("임대 3개월 연장", "임대 3달 연장"),
            ("임대 석 달 연장", "임대 삼 개월 연장"),
            ("공사 2주 연장", "공사 2주일 연장"),
            ("배선 2m 연장", "배선 2미터 연장"),
            ("문 2400mm 주문", "문 2400 주문"),
            ("문 2400mm 주문", "문 2400밀리 주문"),
            ("문 2400 mm 주문", "문 2400mm 주문"),
            ("철물 5kg 주문", "철물 5킬로 주문"),
            ("계약금 3000만원 받기", "계약금 3000 받기"),
            ("계약금 삼백 받기", "계약금 300만 원 받기"),
            ("계약금 3천만원 받기", "계약금 3 천만 원 받기"),
            ("계약금 3천만원 받기", "계약금 3,000만 원 받기"),
            ("계약금 3백만원 받기", "계약금 300만 원 받기"),
            ("계약금 5천원 받기", "계약금 5,000원 받기"),
            ("계약금 2.5천만원 받기", "계약금 2,500만 원 받기"),
            ("잔금 1억 2천만원 받기", "잔금 1억 2,000만 원 받기"),
            ("타일 3천 장 주문", "타일 3,000장 주문"),
            ("타일 십여 장 주문", "타일을 10여 장 주문"),
            ("손님 이십여 명 초대", "손님 20여 명 초대"),
            ("도면 3 보내기", "도면 3번 보내기"),
            ("2차 도면 보내기", "2번째 도면 보내기"),
            ("할인 30프로 확인", "할인 30% 확인"),
            ("할인 반값 확인", "할인 50% 확인"),
            ("방 3개 도배", "세방 도배"),
            ("조명 세등 달기", "조명 3개 달기"),
            ("타일 600 주문하기", "타일 600각 주문하기"),
            ("101-1203 도면 보내기", "101-1203호 도면 보내기"),
            ("견적 3 일정 잡기", "견적 3개 일정 잡기"),
        ] {
            assert!(!another_amount(&[one], other), "{one} / {other}");
            assert!(!another_amount(&[other], one), "{other} / {one}");
        }
    }

    /// Another number, or the same one of something else.
    #[test]
    fn another_number_or_another_thing_counted_is_another_amount() {
        for (one, other) in [
            ("타일 2장 주문", "타일 2개 주문"),
            ("타일 2부 주문", "타일 2장 주문"),
            ("타일 600각 주문", "타일 600장 주문"),
            ("콘센트 3구 달기", "콘센트 3개 달기"),
            ("회의 3시 시작", "회의 3시간 시작"),
            ("공사 3개월 연장", "공사 3주 연장"),
            ("공사 3월 시작", "공사 3개월 시작"),
            ("계약금 3000만원 받기", "계약금 3000원 받기"),
            ("계약금 3천원 받기", "계약금 3천만원 받기"),
            ("계약금 3백원 받기", "계약금 3백만원 받기"),
            ("계약금 3천만원 받기", "계약금 3백만원 받기"),
            ("계약금 3천만원 받기", "계약금 300만 원 받기"),
            ("계약금 3천원 받기", "계약금 3천 만 원 받기"),
            ("발표 5분 준비하기", "발표 6분 준비하기"),
            ("30분 회의 잡기", "30명 회의 잡기"),
            ("2분 뒤 전화하기", "2명 뒤 전화하기"),
            ("선 2m 연장", "선 2mm 연장"),
            ("선 2 m 연장", "선 2개 연장"),
            ("도면 2장 3일에", "도면 2개 3일에"),
            ("도면 3 5장", "도면 3 6장"),
            ("조명 세등 달기", "조명 4등 달기"),
            ("콘센트 두구 달기", "콘센트 3구 달기"),
            ("페인트 한말 주문", "페인트 2말 주문"),
            ("세방 도배", "방 2개 도배"),
            ("타일 열댓 장 주문", "타일 3장 주문"),
            ("할인 반값 확인", "할인 30% 확인"),
        ] {
            assert!(another_amount(&[one], other), "{one} / {other}");
            assert!(another_amount(&[other], one), "{other} / {one}");
        }
    }
}
