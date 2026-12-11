//! The minutes of a model elsewhere (a signed-in tool, a key), in a few
//! large reads and one finishing request (#227, decided by the maintainer;
//! `docs/adr/0003-draft-first-minutes.md`).
//!
//! 1. **Read.** The transcript is cut on a change of speaker into parts of
//!    about [`PART_CHARS`] characters (two for a meeting of two hours,
//!    three for three), a few lines repeated across each cut. Every line of
//!    speech carries its number, the same in every part. The model answers
//!    with the numbers of the lines an item rests on, never with quotes:
//!    the quote and the time are copied from those lines by the machine,
//!    so they cannot be made up, and the answer stays short. The first read
//!    also gives the kind of meeting, a title and the speakers' names.
//! 2. **Draft.** After each part the minutes so far are shown as a draft,
//!    with the stretch of the recording read so far.
//! 3. **Machine checks**, as the window by window way has them, without
//!    the model: numbers in the lines, unsure speech, after the meeting's
//!    end, someone else's story, numbers that disagree, who does a task by
//!    the words of its line, items saying the same thing merged.
//! 4. **What may be missing.** Lines that sound like a promise (a deed of
//!    one's own for later, "…까지", an amount or a date) that no item rests
//!    on are gathered by the machine.
//! 5. **Finish** ([`super::finish`]): one request checks the items against
//!    their lines, settles what disagrees, makes one task of a promise told
//!    twice, looks at what may be missing, and writes the summary and the
//!    story.
//!
//! One request at a time. A request that stalls is stopped and sent once
//! more ([`Pace::timed`]); a part that fails twice is marked as not read and
//! the rest goes on. The job sends no more than its parts, the finishing
//! request and one spare.

use super::*;

/// Characters of what was said in one read (times and names aside): about
/// an hour of talk, which a model reads without dropping the middle (the
/// maintainer's measure).
pub(super) const PART_CHARS: usize = 25_000;
/// Lines repeated at the start of the next part, so an exchange cut by the
/// boundary is read whole once.
const PART_OVERLAP_LINES: usize = 8;
/// How far past its size a part may run to end where the speaker changes.
const PART_STRETCH_LINES: usize = 12;
/// The most items one read gives. A read that gives this many may have
/// left some out, and its part says so.
pub(super) const MOST_ITEMS: usize = 30;
/// The most lines one item rests on.
const MOST_LINES: usize = 3;
/// Lines of one item further apart than this are not read as one stretch:
/// the numbers in the item are looked for around its first line only.
const ONE_STRETCH: usize = 4;
/// The most lines put to the finishing request as maybe missing.
pub(super) const MOST_MISSED: usize = 20;

/// The second rule of [`BASE_RULES`], about quotes, and what the reads say
/// instead: line numbers.
const QUOTE_RULE: &str = "2. 항목마다 근거가 된 말을 그 줄에서 그대로 옮긴 짧은 인용(quote, 8~40자)을 적습니다. 인용은 한 글자도 바꾸지 않습니다.";
const LINES_RULE: &str = "2. 항목마다 근거가 된 줄의 번호(lines)를 1~3개 적습니다. 받아쓴 글의 줄 앞에 붙은 번호를 그대로 씁니다. 인용문은 옮겨 적지 않습니다.";

/// The rules of every read.
fn read_rules() -> String {
    BASE_RULES.replace(QUOTE_RULE, LINES_RULE)
}

/// The meeting as the reads see it: every line, and for every line of
/// speech its number (from 1).
pub(super) struct Numbered {
    pub(super) lines: Vec<Line>,
    /// The number of each of `lines`; `None` for a marker.
    pub(super) numbers: Vec<Option<usize>>,
    /// For each number, the index of its line in `lines`.
    pub(super) speech: Vec<usize>,
}

impl Numbered {
    fn new(lines: Vec<Line>) -> Self {
        let mut numbers = Vec::with_capacity(lines.len());
        let mut speech = Vec::new();
        for (at, line) in lines.iter().enumerate() {
            if line.ms.is_some() {
                speech.push(at);
                numbers.push(Some(speech.len()));
            } else {
                numbers.push(None);
            }
        }
        Self {
            lines,
            numbers,
            speech,
        }
    }

    /// The line of speech numbered `number`.
    pub(super) fn line(&self, number: usize) -> Option<&Line> {
        let at = *self.speech.get(number.checked_sub(1)?)?;
        self.lines.get(at)
    }

    /// The lines `range` as the model reads them, each line of speech with
    /// its number.
    fn text(&self, range: &std::ops::Range<usize>) -> String {
        let mut text = String::new();
        for at in range.clone() {
            let line = &self.lines[at];
            match self.numbers[at] {
                Some(number) => text.push_str(&format!("{number}. {}\n", line.text)),
                None => text.push_str(&format!("   {}\n", line.text)),
            }
        }
        text
    }

    /// The numbers of the lines of speech in `range`.
    fn numbers_in(&self, range: &std::ops::Range<usize>) -> std::ops::RangeInclusive<usize> {
        let numbers: Vec<usize> = self.numbers[range.clone()]
            .iter()
            .flatten()
            .copied()
            .collect();
        match (numbers.first(), numbers.last()) {
            (Some(&first), Some(&last)) => first..=last,
            // None: a range that holds no number.
            _ => std::ops::RangeInclusive::new(1, 0),
        }
    }

    /// Where the lines `range` start and end in the recording.
    fn span(&self, range: &std::ops::Range<usize>) -> (u64, u64) {
        let lines = &self.lines[range.clone()];
        let from = lines.iter().find_map(|line| line.ms).unwrap_or(0);
        let to = lines.iter().map(|line| line.end_ms).max().unwrap_or(from);
        (from, to)
    }
}

/// Cuts `lines` into parts of about `most` characters, each ending where
/// the speaker changes when that comes soon enough, each but the first
/// starting [`PART_OVERLAP_LINES`] lines before the end of the one before.
/// The parts are about the same size and none much longer than `most`:
/// 52,000 characters are three parts of some 17,500, not two of 25,000 and
/// a scrap.
pub(super) fn parts(lines: &[Line], most: usize) -> Vec<std::ops::Range<usize>> {
    // What was said, without the time and the name before it.
    let size = |line: &Line| {
        line.text
            .split_once(": ")
            .map_or(line.text.as_str(), |(_, said)| said)
            .chars()
            .count()
            + 1
    };
    let total: usize = lines.iter().map(size).sum();
    if lines.is_empty() {
        return Vec::new();
    }
    let count = total.div_ceil(most.max(1)).max(1);
    let target = total.div_ceil(count);
    let mut parts: Vec<std::ops::Range<usize>> = Vec::new();
    let mut start = 0;
    while start < lines.len() {
        if parts.len() + 1 >= count {
            parts.push(start..lines.len());
            break;
        }
        let mut end = start;
        let mut chars = 0;
        while end < lines.len() && (end == start || chars + size(&lines[end]) <= target) {
            chars += size(&lines[end]);
            end += 1;
        }
        // On to where the speaker changes, if that is near.
        let mut cut = end;
        while cut < lines.len()
            && cut < end + PART_STRETCH_LINES
            && lines[cut].speaker.is_some()
            && lines[cut].speaker == lines[cut - 1].speaker
        {
            cut += 1;
        }
        if cut < lines.len() && cut < end + PART_STRETCH_LINES {
            end = cut;
        }
        parts.push(start..end);
        if end >= lines.len() {
            break;
        }
        start = end.saturating_sub(PART_OVERLAP_LINES).max(start + 1);
    }
    parts
}

/// The segments of the transcript that make up `line`: its speaker's,
/// from its start to its end.
fn segments_of(index: &Index<'_>, line: &Line) -> Option<std::ops::RangeInclusive<usize>> {
    let start = line.ms?;
    let first = index
        .segments
        .partition_point(|segment| segment.start_ms < start);
    let mut found: Option<(usize, usize)> = None;
    for (at, segment) in index.segments.iter().enumerate().skip(first) {
        if segment.start_ms > line.end_ms {
            break;
        }
        if Some(segment.speaker) != line.speaker {
            continue;
        }
        found = Some(found.map_or((at, at), |(from, _)| (from, at)));
    }
    found.map(|(from, to)| from..=to)
}

/// An item as a read gave it: lines by number.
#[derive(Debug, Clone, Default)]
pub(super) struct Said {
    pub(super) section: String,
    pub(super) text: String,
    pub(super) owner: String,
    pub(super) due: String,
    pub(super) lines: Vec<usize>,
}

/// The item `said` rests on its lines, checked by machine. `None` when it
/// names no line of `allowed`, or a section the template does not have.
/// The quote of each line is the sentence of it closest to what the item
/// says, copied from the transcript.
pub(super) fn item_from_lines(
    said: Said,
    allowed: &std::ops::RangeInclusive<usize>,
    template: &Template,
    numbered: &Numbered,
    index: &Index<'_>,
    transcript: &Transcript,
) -> Option<Item> {
    let section = template.section(&said.section)?.key.clone();
    let mut numbers: Vec<usize> = said
        .lines
        .iter()
        .copied()
        .filter(|number| allowed.contains(number))
        .collect();
    numbers.sort_unstable();
    numbers.dedup();
    numbers.truncate(MOST_LINES);
    let mut sources: Vec<Source> = Vec::new();
    let mut ranges: Vec<(usize, std::ops::RangeInclusive<usize>)> = Vec::new();
    for number in numbers {
        let Some(range) = numbered
            .line(number)
            .and_then(|line| segments_of(index, line))
        else {
            continue;
        };
        let closest = range
            .clone()
            .max_by(|&a, &b| {
                likeness(&said.text, &index.segments[a].text)
                    .total_cmp(&likeness(&said.text, &index.segments[b].text))
            })
            .unwrap_or(*range.start());
        let segment = &index.segments[closest];
        sources.push(Source {
            ms: segment.start_ms,
            quote: segment.text.clone(),
        });
        ranges.push((number, range));
    }
    let (first_number, first) = ranges.first()?.clone();
    let (last_number, last) = ranges.last()?.clone();
    let lines = if last_number - first_number <= ONE_STRETCH {
        *first.start()..=*last.end()
    } else {
        first
    };
    let raw = RawItem {
        section: section.clone(),
        text: said.text,
        owner: said.owner,
        due: said.due,
        near_ms: None,
        quote: String::new(),
    };
    Some(checked(
        section, raw, lines, 1.0, sources, index, transcript,
    ))
}

/// The items of a read's answer, at most [`MOST_ITEMS`], and whether it
/// gave that many.
pub(super) fn read_items(answer: &Value) -> (Vec<Said>, bool) {
    let text_of = |item: &Value, key: &str| {
        item.get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string()
    };
    let all: Vec<Said> = answer
        .get("items")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .map(|item| Said {
            section: text_of(item, "section"),
            text: text_of(item, "text"),
            owner: text_of(item, "owner"),
            due: text_of(item, "due"),
            lines: item
                .get("lines")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_u64)
                .map(|n| n as usize)
                .collect(),
        })
        .filter(|said| !said.text.is_empty())
        .collect();
    let full = all.len() >= MOST_ITEMS;
    (spread(all, MOST_ITEMS), full)
}

/// At most `most` of `all`, taken evenly from the start to the end, in
/// their order: an answer longer than it may be loses as much of its end
/// as of its start, not the end of the part.
pub(super) fn spread<T>(all: Vec<T>, most: usize) -> Vec<T> {
    let count = all.len();
    if count <= most {
        return all;
    }
    let keep: HashSet<usize> = (0..most).map(|at| at * count / most).collect();
    all.into_iter()
        .enumerate()
        .filter(|(at, _)| keep.contains(at))
        .map(|(_, item)| item)
        .collect()
}

/// What the first read says of the meeting as a whole.
struct Opening {
    template_id: Option<String>,
    title: String,
    speakers: Vec<(u32, String)>,
}

/// The kind of meeting, the title and the speakers' names of the first
/// read. A name is kept only when the line given for it (or one beside it)
/// has the name in it, or it was known beforehand.
fn read_opening(
    answer: &Value,
    input: &Input<'_>,
    numbered: &Numbered,
    allowed: &std::ops::RangeInclusive<usize>,
) -> Opening {
    let template_id = answer
        .get("template")
        .and_then(Value::as_str)
        .filter(|id| input.templates.iter().any(|t| t.id == *id))
        .filter(|id| may_choose(input, id))
        .map(str::to_string);
    let title: String = answer
        .get("title")
        .and_then(Value::as_str)
        .map(|title| title.trim().chars().take(40).collect())
        .unwrap_or_default();
    let mut speakers: Vec<(u32, String)> = Vec::new();
    for speaker in answer
        .get("speakers")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice)
    {
        let (Some(id), Some(name), Some(line)) = (
            speaker.get("id").and_then(Value::as_u64),
            speaker.get("name").and_then(Value::as_str),
            speaker.get("line").and_then(Value::as_u64),
        ) else {
            continue;
        };
        let (id, name, line) = (id as u32, name.trim(), line as usize);
        let known = input.transcript.speakers.iter().any(|s| s.id == id);
        let fits = !name.is_empty() && name.chars().count() <= 16 && !speaker_label(name);
        let first = name.split_whitespace().next().map(bare).unwrap_or_default();
        let said = allowed.contains(&line)
            && first.chars().count() >= 2
            && (line.saturating_sub(1)..=line + 1)
                .filter_map(|n| numbered.line(n))
                .any(|l| bare(&l.text).contains(&first));
        let given = input.people.iter().any(|person| person.trim() == name);
        let taken = speakers.iter().any(|(other, _)| *other == id);
        if known && fits && (said || given) && !taken {
            speakers.push((id, name.to_string()));
        }
    }
    Opening {
        template_id,
        title,
        speakers,
    }
}

/// The template's sections as a read is told them.
fn section_list(template: &Template) -> String {
    template
        .sections
        .iter()
        .map(|s| {
            format!(
                "- {} ({}){}: {}\n",
                s.key,
                s.title,
                if s.kind == SectionKind::Actions {
                    ", 할 일 갈래"
                } else {
                    ""
                },
                s.instruction
            )
        })
        .collect()
}

/// The section of `chosen` that an item put in `key` of another template
/// goes to: the one of the same key, else the first list of tasks for a
/// task, else what was left open.
fn section_in(chosen: &Template, templates: &[Template], key: &str) -> String {
    if chosen.section(key).is_some() {
        return key.to_string();
    }
    let was_task = templates
        .iter()
        .filter_map(|t| t.section(key))
        .any(|s| s.kind == SectionKind::Actions);
    if was_task {
        if let Some(task) = chosen
            .sections
            .iter()
            .find(|s| s.kind == SectionKind::Actions)
        {
            return task.key.clone();
        }
    }
    OPEN_SECTION.to_string()
}

/// One read: the request for the lines `range` of the meeting, part
/// `number` of `of`. `choose`: the templates to choose from on the first
/// read when none was given; else `template` is the one.
#[allow(clippy::too_many_arguments)]
fn ask_part(
    input: &Input<'_>,
    template: &Template,
    choose: Option<&[Template]>,
    first: bool,
    numbered: &Numbered,
    range: &std::ops::Range<usize>,
    number: usize,
    of: usize,
    names: &Transcript,
) -> Result<Value> {
    let kinds = match choose {
        Some(templates) => {
            let listing: String = templates
                .iter()
                .map(|t| {
                    format!(
                        "## {}: {} — {}\n{}\n갈래(section):\n{}\n",
                        t.id,
                        t.name,
                        t.description,
                        t.guidance,
                        section_list(t)
                    )
                })
                .collect();
            format!(
                "이 녹음의 종류는 아직 모릅니다. 아래 종류 가운데 가장 맞는 하나를 template에 적고, 항목의 section은 그 종류의 갈래에서 고릅니다.\n\n{listing}"
            )
        }
        None => format!(
            "이 녹음의 종류: {} — {}\n{}\n\n뽑을 갈래(section):\n{}",
            template.name,
            template.description,
            template.guidance,
            section_list(template)
        ),
    };
    let opening = if first {
        let speakers: String = names
            .speakers
            .iter()
            .map(|s| format!("{}={}", s.id, s.name))
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            "\n\n이 부분이 회의의 처음이므로 세 가지를 더 답합니다.\n\
             - title: 이 녹음을 한눈에 알아볼 제목. 받아쓴 글에 나온 말로 20자 안쪽으로 짓습니다(예: \"한빛아파트 상담\", \"주간 회의\"). 날짜는 넣지 않습니다.\n\
             - speakers: 화자가 누구인지 받아쓴 글에서 분명히 알 수 있는 경우만 적습니다. 스스로 이름을 말했거나 다른 사람이 그 화자를 이름으로 부른 경우입니다. id는 화자 번호(목록: {speakers}), name은 이름과 직함(예: \"김서윤 실장\"), line은 그 이름이 나온 줄 번호입니다. 알 수 없는 화자는 넣지 않습니다. 짐작하지 않습니다.{}",
            if choose.is_some() {
                "\n- template: 위 종류 가운데 하나의 id."
            } else {
                ""
            }
        )
    } else {
        String::new()
    };
    let system = format!(
        "당신은 녹음을 받아 적은 글을 읽고 회의록에 들어갈 내용을 뽑는 서기입니다. 받아쓴 글은 말한 줄마다 번호가 붙어 있습니다.\n\n\
         {}\n\n{kinds}\n\
         답하는 방법: summary에는 이 부분에서 무엇을 이야기했고 무엇이 정해졌는지를 한두 문장으로 씁니다. items에는 할 일, 정한 것, 그 밖의 갈래에 들어갈 것을 받아쓴 글의 순서대로 넣습니다. 많아야 {MOST_ITEMS}개이고, 할 일과 정한 것을 빠뜨리지 않는 것이 가장 중요합니다. lines에는 근거가 된 줄 번호를 1~3개 적습니다.{opening}",
        read_rules()
    );
    let mut user = String::new();
    if !input.recorded_on.is_empty() {
        user.push_str(&format!("녹음한 날: {}\n", input.recorded_on));
    }
    if !input.people.is_empty() {
        user.push_str(&format!("참석자: {}\n", input.people.join(", ")));
    }
    if !input.context.is_empty() {
        user.push_str(&format!(
            "녹음한 사람이 미리 알려 준 것(이름·용어의 바른 표기로만 쓰고, 이것만으로 항목을 만들지 않음):\n{}\n",
            input.context
        ));
    }
    let whole = if of > 1 {
        format!(" (회의 전체를 {of}부분으로 나눈 가운데 {number}번째. 앞뒤 부분과 몇 줄 겹칩니다)")
    } else {
        String::new()
    };
    user.push_str(&format!("\n받아쓴 글{whole}:\n{}", numbered.text(range)));

    let keys: Vec<String> = match choose {
        Some(templates) => {
            let mut keys: Vec<String> = Vec::new();
            for key in templates
                .iter()
                .flat_map(|t| t.sections.iter().map(|s| &s.key))
            {
                if !keys.contains(key) {
                    keys.push(key.clone());
                }
            }
            keys
        }
        None => template.sections.iter().map(|s| s.key.clone()).collect(),
    };
    let mut properties = serde_json::Map::new();
    properties.insert("summary".into(), json!({ "type": "string" }));
    properties.insert(
        "items".into(),
        json!({
            "type": "array",
            "items": {
                "type": "object",
                "properties": {
                    "section": { "type": "string", "enum": keys },
                    "text": { "type": "string" },
                    "owner": { "type": "string" },
                    "due": { "type": "string" },
                    "lines": { "type": "array", "items": { "type": "integer" } }
                },
                "required": ["section", "text", "owner", "due", "lines"],
                "additionalProperties": false
            }
        }),
    );
    if first {
        properties.insert("title".into(), json!({ "type": "string" }));
        properties.insert(
            "speakers".into(),
            json!({
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "id": { "type": "integer" },
                        "name": { "type": "string" },
                        "line": { "type": "integer" }
                    },
                    "required": ["id", "name", "line"],
                    "additionalProperties": false
                }
            }),
        );
        if let Some(templates) = choose {
            let ids: Vec<&str> = templates.iter().map(|t| t.id.as_str()).collect();
            properties.insert("template".into(), json!({ "type": "string", "enum": ids }));
        }
    }
    let required: Vec<String> = properties.keys().cloned().collect();
    let schema = json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false
    });
    ask_as(input, Kind::Read, &system, &user, &schema)
}

/// Lines that sound like a promise or a settled number (a deed of one's
/// own for later, "…까지", an amount or a date) that no item rests on: the
/// finishing request looks at them for what the reads may have missed.
/// Those with a deed of one's own first; at most [`MOST_MISSED`].
pub(super) fn maybe_missed(numbered: &Numbered, used: &HashSet<usize>) -> Vec<usize> {
    const SETTLING: [&str; 6] = ["까지", "하기로", "할게", "부탁", "약속", "정할게"];
    const UNITS: [&str; 7] = ["원", "만", "천", "일", "월", "주", "시"];
    let mut deeds: Vec<usize> = Vec::new();
    let mut others: Vec<usize> = Vec::new();
    for number in 1..=numbered.speech.len() {
        if used.contains(&number) {
            continue;
        }
        let Some(line) = numbered.line(number) else {
            continue;
        };
        // The words, without "[00:12:03] 이름: ".
        let said = line
            .text
            .split_once(": ")
            .map_or(line.text.as_str(), |(_, said)| said);
        let squeezed: String = said.chars().filter(|c| !c.is_whitespace()).collect();
        if OWN_DEEDS.iter().any(|deed| squeezed.contains(deed)) {
            deeds.push(number);
        } else if SETTLING.iter().any(|word| squeezed.contains(word))
            || (!numbers_in(said).is_empty() && UNITS.iter().any(|unit| said.contains(unit)))
        {
            others.push(number);
        }
    }
    deeds.extend(others);
    deeds.truncate(MOST_MISSED);
    deeds.sort_unstable();
    deeds
}

/// Writes minutes with a model elsewhere. `Ok(None)` when `cancelled` was
/// set along the way.
pub(super) fn write(
    input: &Input<'_>,
    progress: &dyn Fn(Progress),
    cancelled: &AtomicBool,
    draft: Option<&dyn Fn(Output)>,
) -> Result<Option<Output>> {
    let stop = || cancelled.load(Ordering::Acquire);
    let started = std::time::Instant::now();
    let given = fixed_template(input);
    let fallback = || {
        input
            .templates
            .iter()
            .find(|t| t.id == DEFAULT_TEMPLATE)
            .or_else(|| input.templates.first())
    };
    let mut template = given
        .and_then(|id| input.templates.iter().find(|t| t.id == id))
        .or_else(fallback)
        .ok_or_else(|| anyhow!("there are no minutes templates"))?;
    // The kinds the model may pick from: not a memo when others were there.
    let choosable: Vec<Template> = input
        .templates
        .iter()
        .filter(|t| may_choose(input, &t.id))
        .cloned()
        .collect();
    let choose = given.is_none().then_some(choosable.as_slice());

    let mut named = heard(input.transcript);
    let gaps_ms: Vec<u64> = input.gaps.iter().map(|gap| gap.at_ms).collect();
    let end_ms = super::facts::meeting_end(&named);
    let lines_of = |named: &Transcript| -> Vec<Line> {
        windows(
            named,
            input.marks_ms,
            input.mark_notes,
            end_ms,
            input.gaps,
            usize::MAX,
        )
        .into_iter()
        .next()
        .unwrap_or_default()
    };
    let mut numbered = Numbered::new(lines_of(&named));
    let ranges = parts(&numbered.lines, PART_CHARS);
    let of = ranges.len();
    // Every part read once, and the finishing request.
    input.pace.plan(of + 1);
    info!(
        "Reading the minutes in {of} parts of {} lines ({} characters)",
        numbered.speech.len(),
        numbered
            .lines
            .iter()
            .map(|l| l.text.chars().count())
            .sum::<usize>()
    );

    let mut parts_read: Vec<ReadPart> = ranges
        .iter()
        .map(|range| {
            let (from_ms, to_ms) = numbered.span(range);
            ReadPart {
                from_ms,
                to_ms,
                state: PartState::Waiting,
            }
        })
        .collect();
    let mut summaries: Vec<String> = Vec::new();
    let mut items: Vec<Item> = Vec::new();
    let mut used: HashSet<usize> = HashSet::new();
    let mut dropped = 0u32;
    let mut title = String::new();
    let mut speaker_names: Vec<(u32, String)> = Vec::new();
    let mut opened = false;
    let mut first_error: Option<anyhow::Error> = None;

    for (at, range) in ranges.iter().enumerate() {
        if stop() {
            return Ok(None);
        }
        progress(Progress::at("reading_minutes", at, of, 0.0, 0.85));
        // The parts after this one and the finishing request keep a try.
        input.pace.keep(of - at);
        let first = !opened;
        let answer = ask_part(
            input,
            template,
            if first { choose } else { None },
            first,
            &numbered,
            range,
            at + 1,
            of,
            &named,
        );
        let answer = match answer {
            Ok(answer) => answer,
            Err(e) => {
                let text = format!("{e:#}");
                warn!("Part {} of {of} could not be read: {text}", at + 1);
                parts_read[at].state = PartState::Unread;
                // A way that cannot be used now (a plan run out, a tool
                // signed out, a key or model refused, no tool at all)
                // fails the same for every part: the job ends with what
                // was said, so the queue waits for the plan or goes on to
                // the next way, and the user is told why.
                let hopeless = ["is not installed", "no API key", "did not answer within"];
                if llm::cannot_use(&text)
                    || llm::refuses_model(&text)
                    || hopeless.iter().any(|h| text.contains(h))
                {
                    return Err(e);
                }
                first_error.get_or_insert(e);
                continue;
            }
        };
        if first {
            opened = true;
            let allowed = numbered.numbers_in(range);
            let opening = read_opening(&answer, input, &numbered, &allowed);
            if given.is_none() {
                if let Some(chosen) = opening
                    .template_id
                    .as_deref()
                    .and_then(|id| input.templates.iter().find(|t| t.id == id))
                {
                    template = chosen;
                }
            }
            title = opening.title;
            speaker_names = opening.speakers;
            if !speaker_names.is_empty() {
                for (id, name) in &speaker_names {
                    if let Some(speaker) = named.speakers.iter_mut().find(|s| s.id == *id) {
                        speaker.name = name.clone();
                    }
                }
                // The next parts read the names.
                numbered = Numbered::new(lines_of(&named));
            }
        }
        let index = Index::new(&named).cut_at(&gaps_ms);
        let allowed = numbered.numbers_in(range);
        if let Some(summary) = answer.get("summary").and_then(Value::as_str) {
            let summary = summary.trim();
            if !summary.is_empty() {
                summaries.push(summary.to_string());
            }
        }
        let (said, full) = read_items(&answer);
        parts_read[at].state = if full {
            warn!(
                "Part {} of {of} gave {MOST_ITEMS} items, as many as it may: some may be missing",
                at + 1
            );
            PartState::Full
        } else {
            PartState::Read
        };
        for mut said in said {
            if choose.is_some() {
                said.section = section_in(template, input.templates, &said.section);
            }
            let cited = said.lines.clone();
            match item_from_lines(said, &allowed, template, &numbered, &index, &named) {
                Some(mut item) => {
                    used.extend(cited.into_iter().filter(|n| allowed.contains(n)));
                    if after_the_end(&item, &index, end_ms) {
                        push_reason(&mut item.entry, CheckReason::AfterTheEnd);
                    }
                    mark_elsewhere(&mut item, template, &index, &named, input.customer);
                    items.push(item);
                }
                None => dropped += 1,
            }
        }
        // The draft so far, while the rest is read and the minutes are
        // finished.
        if let Some(show) = draft {
            let entries = machine_checked(items.clone(), template, &named, input, end_ms);
            let mut minutes = assemble(
                input,
                template,
                entries,
                &title,
                summaries.join(" "),
                dropped,
                parts_read.clone(),
            );
            minutes.draft = true;
            minutes.verified = 0;
            info!(
                "Draft of {} of {of} parts in {:.0}s",
                at + 1,
                started.elapsed().as_secs_f32()
            );
            show(Output {
                minutes,
                speaker_names: speaker_names.clone(),
            });
        }
    }
    if stop() {
        return Ok(None);
    }
    if !opened {
        return Err(first_error.unwrap_or_else(|| anyhow!("no part of the meeting could be read")));
    }
    info!(
        "Read {} items from {of} parts ({} not on a line of the part)",
        items.len(),
        dropped
    );

    // Finish.
    progress(Progress::at("finishing_minutes", 0, 0, 0.85, 0.85));
    input.pace.keep(0);
    let index = Index::new(&named).cut_at(&gaps_ms);
    let mut entries = machine_checked(items, template, &named, input, end_ms);
    let missed = maybe_missed(&numbered, &used);
    let mut people: Vec<String> = input.people.to_vec();
    for speaker in &named.speakers {
        if !speaker_label(&speaker.name) && !people.contains(&speaker.name) {
            people.push(speaker.name.clone());
        }
    }
    let make = |said: Said| -> Option<Item> {
        let all = 1..=numbered.speech.len();
        let mut item = item_from_lines(said, &all, template, &numbered, &index, &named)?;
        if after_the_end(&item, &index, end_ms) {
            push_reason(&mut item.entry, CheckReason::AfterTheEnd);
        }
        mark_elsewhere(&mut item, template, &index, &named, input.customer);
        Some(item)
    };
    let missed_lines: Vec<(usize, String)> = missed
        .iter()
        .filter_map(|&n| numbered.line(n).map(|line| (n, line.text.clone())))
        .collect();
    let finished = super::finish::finish(
        input,
        template,
        &mut entries,
        &super::finish::Around {
            index: &index,
            transcript: &named,
            missed: &missed_lines,
            people: &people,
        },
        &make,
    );
    dropped += finished.dropped;
    owners_by_name(template, &mut entries, &named, input.customer);
    dropped += keep_checks(template, &mut entries, MOST_CHECKS);
    // The finishing request's line, checked there; when it could not be
    // asked, the parts' own lines, each kept only if every number in it was
    // said in the meeting.
    let summary = if finished.checked {
        finished.summary.clone()
    } else {
        let said = digits_of(
            &numbered
                .lines
                .iter()
                .map(|l| l.text.as_str())
                .collect::<Vec<_>>()
                .join(" "),
        );
        summaries
            .iter()
            .filter(|line| numbers_in(line).iter().all(|n| said.contains(n.as_str())))
            .cloned()
            .collect::<Vec<_>>()
            .join(" ")
    };
    if !finished.title.is_empty() && title.is_empty() {
        title = finished.title.clone();
    }
    let mut minutes = assemble(
        input, template, entries, &title, summary, dropped, parts_read,
    );
    minutes.story = finished.story;
    minutes.feedback = finished.feedback;
    minutes.not_rechecked = !finished.checked;
    if !finished.checked {
        // Nothing was put to the checker: nothing counts as checked.
        minutes.verified = 0;
    }
    progress(Progress::at("finishing_minutes", 1, 1, 0.85, 1.0));
    info!(
        "Minutes in {:.0}s; requests: {}",
        started.elapsed().as_secs_f32(),
        input.pace.told(input.provider)
    );
    Ok(Some(Output {
        minutes,
        speaker_names,
    }))
}

/// The machine's checks on the items read so far: those that say the same
/// thing merged, amounts that do not add up or disagree, who does a task
/// by the words of its line.
fn machine_checked(
    items: Vec<Item>,
    template: &Template,
    named: &Transcript,
    input: &Input<'_>,
    end_ms: Option<u64>,
) -> Vec<(String, Entry)> {
    let mut entries = compose(items).entries;
    mark_sums(&mut entries);
    check_choices(&mut entries);
    let disagreeing = mark_disagreements(template, &mut entries, named, end_ms);
    if disagreeing > 0 {
        info!("Numbers that disagree with each other: {disagreeing}");
    }
    owners_by_name(template, &mut entries, named, input.customer);
    for (_, entry) in &mut entries {
        if entry.id.is_empty() {
            entry.id = new_entry_id();
        }
    }
    entries
}

/// Minutes of `entries`, at most [`MOST_CHECKS`] of them to be heard.
fn assemble(
    input: &Input<'_>,
    template: &Template,
    mut entries: Vec<(String, Entry)>,
    title: &str,
    summary: String,
    mut dropped: u32,
    parts: Vec<ReadPart>,
) -> Minutes {
    dropped += keep_checks(template, &mut entries, MOST_CHECKS);
    let to_check = entries.iter().filter(|(_, e)| e.needs_check()).count() as u32;
    Minutes {
        template_id: template.id.clone(),
        template_name: template.name.clone(),
        title: title.to_string(),
        summary,
        story: Vec::new(),
        feedback: None,
        sections: sections_of(template, &entries),
        verified: entries.len() as u32 - to_check,
        to_check,
        dropped,
        not_rechecked: false,
        written_by: llm::in_use(input.provider).label(),
        draft: false,
        parts,
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_help::*;
    use super::*;

    fn line(ms: u64, speaker: u32, text: &str) -> Line {
        Line {
            ms: Some(ms),
            end_ms: ms + 4_000,
            speaker: Some(speaker),
            text: format!("[{}] 화자 {speaker}: {text}", clock(ms)),
        }
    }

    #[test]
    fn the_reads_ask_for_line_numbers_not_quotes() {
        let rules = read_rules();
        assert!(rules.contains(LINES_RULE));
        assert!(!rules.contains("quote"));
    }

    /// #227: two hours are two reads, three hours three, each ending where
    /// the speaker changes, a few lines shared across each cut, and every
    /// line in some part.
    #[test]
    fn a_long_meeting_is_read_in_parts_of_an_hour() {
        let said = "다음 주까지 도면을 다시 그려서 보내 드리겠습니다 그리고 견적도 함께 볼게요";
        let make = |count: usize| -> Vec<Line> {
            (0..count)
                .map(|at| line(at as u64 * 10_000, (at / 3 % 2) as u32 + 1, said))
                .collect()
        };
        // Some 43 characters said a line: 600 lines are about 26,000.
        let short = parts(&make(300), PART_CHARS);
        assert_eq!(short.len(), 1);
        for (count, expected) in [(700, 2), (1_300, 3)] {
            let lines = make(count);
            let cut = parts(&lines, PART_CHARS);
            assert_eq!(cut.len(), expected, "{count} lines");
            assert_eq!(cut[0].start, 0);
            assert_eq!(cut.last().unwrap().end, lines.len());
            for pair in cut.windows(2) {
                let shared = pair[0].end - pair[1].start;
                assert_eq!(shared, PART_OVERLAP_LINES);
                // The cut is where the speaker changes.
                assert_ne!(lines[pair[0].end].speaker, lines[pair[0].end - 1].speaker);
            }
            for range in &cut {
                let chars: usize = lines[range.clone()]
                    .iter()
                    .map(|l| l.text.split_once(": ").unwrap().1.chars().count() + 1)
                    .sum();
                assert!(chars <= PART_CHARS + 2_000, "{chars}");
            }
        }
    }

    /// #227: the model names lines; the quote and the time are the
    /// transcript's own, and a line outside the part, or none, gives no
    /// item.
    #[test]
    fn an_item_rests_on_the_lines_it_names() {
        let transcript = transcript();
        let index = Index::new(&transcript);
        let numbered = Numbered::new(
            windows(&transcript, &[], &[], None, &[], usize::MAX)
                .into_iter()
                .next()
                .unwrap(),
        );
        let template = consult();
        let all = 1..=numbered.speech.len();
        let number = (1..=numbered.speech.len())
            .find(|&n| numbered.line(n).unwrap().text.contains("신발장 도면"))
            .unwrap();
        let said = Said {
            section: "our_tasks".into(),
            text: "신발장 도면 다시 그려 보내기".into(),
            owner: String::new(),
            due: "금요일까지".into(),
            lines: vec![number],
        };
        let item = item_from_lines(
            said.clone(),
            &all,
            &template,
            &numbered,
            &index,
            &transcript,
        )
        .unwrap();
        let source = &item.entry.sources[0];
        assert_eq!(source.ms, 11_000);
        assert!(transcript
            .segments
            .iter()
            .any(|s| s.start_ms == source.ms && s.text == source.quote));
        assert!(!item.entry.reasons.contains(&CheckReason::LooseQuote));

        // A line the part does not have.
        let elsewhere = std::ops::RangeInclusive::new(1, 0);
        assert!(item_from_lines(
            said.clone(),
            &elsewhere,
            &template,
            &numbered,
            &index,
            &transcript
        )
        .is_none());
        // No line at all.
        let bare = Said {
            lines: Vec::new(),
            ..said
        };
        assert!(item_from_lines(bare, &all, &template, &numbered, &index, &transcript).is_none());
    }

    #[test]
    fn a_full_read_says_it_may_have_left_some_out() {
        let item =
            json!({"section": "decisions", "text": "정함", "owner": "", "due": "", "lines": [1]});
        let answer = json!({"summary": "", "items": vec![item.clone(); MOST_ITEMS + 4]});
        let (said, full) = read_items(&answer);
        assert!(full);
        assert_eq!(said.len(), MOST_ITEMS);
        // Too many: kept evenly from start to end.
        let kept = spread((0..90).collect::<Vec<usize>>(), 30);
        assert_eq!(kept.len(), 30);
        assert_eq!((kept[0], kept[29]), (0, 87));
        assert_eq!(spread(vec![1, 2], 30), vec![1, 2]);
        let answer = json!({"summary": "", "items": [item]});
        assert!(!read_items(&answer).1);
    }

    /// What may be missing: lines that sound like a promise and that no
    /// item rests on, a deed of one's own first.
    #[test]
    fn lines_that_sound_like_a_promise_are_gathered() {
        let numbered = Numbered::new(vec![
            line(1_000, 1, "안녕하세요 반갑습니다"),
            line(5_000, 1, "제가 견적서 보내 드리겠습니다"),
            line(9_000, 2, "예산은 3천만 원 정도 생각해요"),
            line(13_000, 2, "금요일까지 알려 주세요"),
            line(17_000, 1, "네 좋습니다"),
        ]);
        let used: HashSet<usize> = [4].into_iter().collect();
        assert_eq!(maybe_missed(&numbered, &used), vec![2, 3]);
    }

    #[test]
    fn a_name_needs_its_line() {
        let transcript = transcript();
        let numbered = Numbered::new(vec![
            line(1_000, 1, "저는 김서윤 실장입니다"),
            line(5_000, 2, "네 반갑습니다"),
        ]);
        let templates = vec![consult()];
        let input = test_input(&transcript, &templates);
        let answer = json!({
            "title": "상담",
            "speakers": [
                {"id": 1, "name": "김서윤 실장", "line": 1},
                {"id": 2, "name": "박도현 소장", "line": 2},
                {"id": 1, "name": "화자 1", "line": 1}
            ]
        });
        let opening = read_opening(&answer, &input, &numbered, &(1..=2));
        assert_eq!(opening.speakers, vec![(1, "김서윤 실장".to_string())]);
        assert_eq!(opening.title, "상담");
    }

    /// #263: a model that calls a meeting of several people a memo is not
    /// followed.
    #[test]
    fn a_memo_is_not_taken_from_the_model_when_others_were_there() {
        let transcript = transcript();
        let numbered = Numbered::new(vec![line(1_000, 0, "주방은 1안으로 가겠습니다.")]);
        let templates = crate::seogi::templates::built_in();
        let mut input = test_input(&transcript, &templates);
        let answer = json!({ "template": "memo", "title": "상담", "speakers": [] });
        let alone = read_opening(&answer, &input, &numbered, &(1..=1));
        assert_eq!(alone.template_id.as_deref(), Some("memo"));
        let people = ["고객".to_string(), "설계 담당".into(), "시공 담당".into()];
        input.people = &people;
        let together = read_opening(&answer, &input, &numbered, &(1..=1));
        assert_eq!(together.template_id, None);
    }

    #[test]
    fn a_section_of_another_kind_finds_its_place() {
        let templates = crate::seogi::templates::built_in();
        let consult = templates.iter().find(|t| t.id == "consult").unwrap();
        assert_eq!(section_in(consult, &templates, "our_tasks"), "our_tasks");
        let meeting = templates.iter().find(|t| t.id == "meeting").unwrap();
        let task = meeting
            .sections
            .iter()
            .find(|s| s.kind == SectionKind::Actions)
            .unwrap();
        assert_eq!(section_in(meeting, &templates, "our_tasks"), task.key);
        assert_eq!(section_in(meeting, &templates, "no_such"), OPEN_SECTION);
    }

    /// #239 on the way of a model elsewhere: the reads name lines for the
    /// design choices as for anything else, and the same machine check puts
    /// them in order; a liking read as decided is not written so.
    #[test]
    fn the_reads_give_design_choices_by_line_number() {
        let transcript = compared();
        let index = Index::new(&transcript);
        let numbered = Numbered::new(
            windows(&transcript, &[], &[], None, &[], usize::MAX)
                .into_iter()
                .next()
                .unwrap(),
        );
        let template = consult();
        assert!(section_list(&template).contains("- choices (시안 결정): "));
        let templates = vec![template.clone()];
        let input = test_input(&transcript, &templates);
        let all = 1..=numbered.speech.len();
        let number = |words: &str| {
            (1..=numbered.speech.len())
                .find(|&n| numbered.line(n).unwrap().text.contains(words))
                .unwrap()
        };
        let said = |text: &str, lines: Vec<usize>| Said {
            section: CHOICES_SECTION.into(),
            text: text.into(),
            owner: String::new(),
            due: String::new(),
            lines,
        };
        let items: Vec<Item> = [
            said("객실 — 정함: 3번", vec![number("객실은 3번으로")]),
            said("1층 로비 — 정함: A안", vec![number("A안이 마음에")]),
        ]
        .into_iter()
        .filter_map(|said| item_from_lines(said, &all, &template, &numbered, &index, &transcript))
        .collect();
        let entries = machine_checked(items, &template, &transcript, &input, None);
        let minutes = minutes_of(&template, &entries);
        let choices = minutes
            .sections
            .iter()
            .find(|s| s.key == CHOICES_SECTION)
            .unwrap();
        assert_eq!(choices.entries[0].text, "객실 — 정함: 3번");
        assert_eq!(
            choices.entries[0].sources[0].quote,
            "객실은 3번으로 할게요."
        );
        assert_eq!(
            choices.entries[1].text,
            "1층 로비 — 미정: 정하지 않음, 기운 쪽: A안"
        );
        assert!(choices.entries[1]
            .reasons
            .contains(&CheckReason::NotSettled));
    }
}
