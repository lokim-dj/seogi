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

/// A number and what it counts ("2" of "장"), as far as that is known.
type Amount = (String, String);

/// What is counted, besides the units [`numbers`] knows.
const COUNTED: &[&str] = &[
    "천", "백", "십", "만", "억", "조", "짝", "칸", "줄", "켤레", "세트", "박스", "통", "포", "벌",
    "채", "자루", "판", "롤", "단", "묶음", "팀", "집", "차례", "건", "쌍", "병", "봉", "주", "해",
    "틀", "면", "겹", "톤", "바퀴", "사람", "자리", "나절",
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
        .map(|(figure, end)| (figure, unit(&text[end..])))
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

/// The amounts a word starts with, `next` being what comes after it.
fn in_word(word: &str, next: &str) -> Vec<Amount> {
    let one = |value: &str, unit: String| vec![(value.to_string(), unit)];
    let lower = word.to_lowercase();
    if let Some((_, value)) = ENGLISH.iter().find(|(w, _)| *w == lower) {
        return one(value, String::new());
    }
    if let Some((_, value)) = DAYS.iter().find(|(w, _)| word.starts_with(w)) {
        return one(value, "일".to_string());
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
            return one(&value.to_string(), after(&rest, next));
        }
    }
    let n = letters.iter().take_while(|&&c| numbers::is_sino(c)).count();
    if n == 0 {
        return Vec::new();
    }
    let (run, rest) = (&letters[..n], tail(n));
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

/// What a number counts: written onto it, or the start of the next word.
fn after(rest: &str, next: &str) -> String {
    if rest.is_empty() {
        unit(next)
    } else {
        unit(rest)
    }
}

/// The unit `text` starts with, if it does with one.
fn unit(text: &str) -> String {
    let latin: String = text.chars().take_while(char::is_ascii_alphabetic).collect();
    if !latin.is_empty() {
        return latin.to_lowercase();
    }
    let text = text.trim_start();
    numbers::unit_words()
        .chain(COUNTED.iter().copied())
        .filter(|unit| text.starts_with(unit))
        .max_by_key(|unit| unit.len())
        .unwrap_or_default()
        .to_string()
}

/// What each of two lists of amounts has and the other has not.
fn unshared(one: &[Amount], other: &[Amount]) -> (usize, usize) {
    let mut left = other.to_vec();
    let mut only_one = 0;
    for amount in one {
        match left.iter().position(|o| o == amount) {
            Some(at) => {
                left.remove(at);
            }
            None => only_one += 1,
        }
    }
    (only_one, left.len())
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
}
