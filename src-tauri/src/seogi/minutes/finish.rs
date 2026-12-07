//! The one request that finishes the minutes of a model elsewhere (#227):
//! in place of the checker's batches, reconciling, tidying the tasks, the
//! summary and the story, each a request of its own before.
//!
//! The items that passed the machine's checks (at most [`MOST_ITEMS`],
//! tasks and decisions first) are sent with the lines around what each
//! rests on, with the pairs that may disagree and the lines that may hold
//! something the reads missed, some 15,000 to 20,000 characters. The answer
//! is held to what was said as the separate requests held it: an item the
//! lines do not back goes, a doubt is marked, the later word stands, an
//! owner is one of those offered, an item found among the missed lines
//! rests on that line, and a sentence of the story or a point of the
//! feedback rests only on items that still stand, compared by machine.
//! When the request fails twice the minutes are kept as the reads and the
//! machine left them, the tasks and decisions marked as not checked.

use super::read::Said;
use super::*;

/// The most items put to the finishing request of a meeting up to two
/// hours, and of any meeting.
pub(super) const MOST_ITEMS: usize = 60;
const MOST_ITEMS_EVER: usize = 110;
/// Characters of items and their lines in it, for each item it may hold.
const CHARS_PER_ITEM: usize = 300;
/// The most characters of items and their lines in it, up to two hours.
pub(super) const FINISH_CHARS: usize = MOST_ITEMS * CHARS_PER_ITEM;

/// The most items put to the finishing request of a meeting that talked
/// `talk_ms`: 60 up to two hours, then 25 more for each further hour, to
/// 110. A long meeting's story is written from these, and with 60 a
/// four-hour one told no more than a two-hour one. Still one request.
pub(super) fn most_items(talk_ms: u64) -> usize {
    let past = talk_ms.saturating_sub(2 * 3_600_000) as usize;
    (MOST_ITEMS + past * 25 / 3_600_000).min(MOST_ITEMS_EVER)
}
/// The most items it may add from the lines that may hold something
/// missed.
const MOST_FOUND: usize = 10;

/// What the finishing request reads beside the items.
pub(super) struct Around<'a> {
    pub(super) index: &'a Index<'a>,
    pub(super) transcript: &'a Transcript,
    /// Lines no item rests on that sound like a promise: number and line.
    pub(super) missed: &'a [(usize, String)],
    /// The people who may do a task.
    pub(super) people: &'a [String],
}

/// What the finishing request gave.
#[derive(Debug, Default)]
pub(super) struct Finished {
    pub(super) summary: String,
    pub(super) title: String,
    pub(super) story: Vec<StoryPart>,
    pub(super) feedback: Option<super::feedback::Feedback>,
    /// Items left out because the lines do not back them, or a later word
    /// replaced them.
    pub(super) dropped: u32,
    /// Whether the request was answered: the items were checked.
    pub(super) checked: bool,
}

/// One item as the finishing request reads it, without its number: what
/// it says and the lines around the first places it rests on.
fn block(
    template: &Template,
    key: &str,
    entry: &Entry,
    around: &Around<'_>,
    gaps: &[crate::seogi::store::Gap],
) -> String {
    let section = template.section(key).map_or(key, |s| s.title.as_str());
    let mut block = format!("[{section}] {}", entry.text);
    if !entry.owner.is_empty() {
        block.push_str(&format!(" / 담당: {}", entry.owner));
    }
    if !entry.due.is_empty() {
        block.push_str(&format!(" / 기한: {}", entry.due));
    }
    block.push('\n');
    let segments = around.index.segments;
    if segments.is_empty() {
        return block;
    }
    for source in entry.sources.iter().take(2) {
        let at = segments
            .iter()
            .position(|segment| segment.start_ms == source.ms)
            .unwrap_or(0);
        let first = at.saturating_sub(2);
        let last = (at + 2).min(segments.len() - 1);
        claims::push_lines(&mut block, around.transcript, &segments[first..=last], gaps);
    }
    block
}

/// Which entries are put to the request, by position: tasks and decisions
/// and the site first, then by weight, as many as fit; in the order they
/// were said.
fn chosen(
    template: &Template,
    entries: &[(String, Entry)],
    sizes: &[usize],
    most: usize,
) -> Vec<usize> {
    let mut order: Vec<usize> = (0..entries.len()).collect();
    order.sort_by_key(|&at| {
        let (key, entry) = &entries[at];
        let first = commits(template, key) || key == SITE_SECTION;
        (
            std::cmp::Reverse(first),
            std::cmp::Reverse(weight(template, key, entry)),
            entry.sources.first().map_or(0, |s| s.ms),
        )
    });
    let mut taken: Vec<usize> = Vec::new();
    let mut used = 0;
    for at in order {
        if taken.len() >= most {
            break;
        }
        if used + sizes[at] > most * CHARS_PER_ITEM && !taken.is_empty() {
            continue;
        }
        used += sizes[at];
        taken.push(at);
    }
    taken.sort_by_key(|&at| entries[at].1.sources.first().map_or(0, |s| s.ms));
    taken
}

/// Finishes the minutes: `entries` are checked, settled, tidied and added
/// to in place. `make` turns an item named by a line into one checked by
/// machine.
pub(super) fn finish(
    input: &Input<'_>,
    template: &Template,
    entries: &mut Vec<(String, Entry)>,
    around: &Around<'_>,
    make: &dyn Fn(Said) -> Option<Item>,
) -> Finished {
    for (_, entry) in entries.iter_mut() {
        if entry.id.is_empty() {
            entry.id = new_entry_id();
        }
    }
    let blocks: Vec<String> = entries
        .iter()
        .map(|(key, entry)| block(template, key, entry, around, input.gaps))
        .collect();
    let sizes: Vec<usize> = blocks.iter().map(|b| b.chars().count() + 8).collect();
    let picked = chosen(template, entries, &sizes, most_items(talk_ms(input)));
    // The items by their number in the request (from 1), as they were.
    let cited: Vec<(String, Entry)> = picked.iter().map(|&at| entries[at].clone()).collect();
    let listing: String = picked
        .iter()
        .enumerate()
        .map(|(number, &at)| format!("### {}\n{}\n", number + 1, blocks[at]))
        .collect();

    // Facts and choices that may say different things of one matter.
    let facts: Vec<usize> = (0..cited.len())
        .filter(|&n| {
            cited[n].0 != CHOICES_SECTION
                && template
                    .section(&cited[n].0)
                    .is_some_and(|s| s.kind != SectionKind::Actions)
        })
        .collect();
    let said: Vec<super::facts::Said<'_>> = facts
        .iter()
        .map(|&n| super::facts::Said {
            section: cited[n].0.as_str(),
            text: cited[n].1.text.as_str(),
            ms: cited[n].1.sources.first().map_or(0, |s| s.ms),
        })
        .collect();
    let pairs: Vec<(usize, usize)> = super::facts::clashes(&said, OPEN_SECTION, MOST_CLASHES)
        .into_iter()
        .map(|(x, y, _)| (facts[x], facts[y]))
        .collect();
    let pair_listing: String = pairs
        .iter()
        .enumerate()
        .map(|(number, (a, b))| format!("P{}: {}번(먼저)과 {}번(나중)\n", number + 1, a + 1, b + 1))
        .collect();

    let mut owners: Vec<String> = around
        .people
        .iter()
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty() && !speaker_label(name))
        .collect();
    for (key, _) in &cited {
        if let Some(side) = side_of(key) {
            if !owners.iter().any(|owner| owner == side) {
                owners.push(side.to_string());
            }
        }
    }
    let missed_listing: String = around
        .missed
        .iter()
        .map(|(number, text)| format!("{number}. {text}\n"))
        .collect();

    let feedback_rules = template.feedback.then(|| {
        let talk = crate::seogi::talk::measure(around.transcript);
        let line: Vec<String> = talk
            .speakers
            .iter()
            .map(|s| {
                format!(
                    "{} {:.0}% (질문 {}번, 상대 말이 끝나기 전에 이어받음 {}번)",
                    around.transcript.speaker_name(s.speaker),
                    s.share,
                    s.questions,
                    s.cut_ins
                )
            })
            .collect();
        let refs: Vec<(&str, &Entry)> = Vec::new();
        let (system, _, schema) = super::feedback::request(&refs, input.feedback_rules, "");
        (system, schema, line.join(", "))
    });

    let system = format!(
        "당신은 회의록을 마무리하는 서기입니다. 녹음에서 뽑은 항목들이 번호와 함께, 근거가 된 녹음의 대목과 같이 주어집니다. 대목에 적힌 말만 보고 답합니다. 새로운 사실, 숫자, 이름을 지어내지 않습니다.\n\n\
         1. verdicts: 항목 번호마다 하나씩 판정합니다.\n\
         - supported: 대목이 그 항목을 분명히 말한다.\n\
         - partly: 비슷한 말은 있지만 정한 것인지, 누가 하는지, 내용이 맞는지가 분명하지 않다.\n\
         - unsupported: 대목에 그런 말이 없다. 대목이 다른 현장이나 말하는 사람 자신의 집 이야기인데 이 회의 고객의 일로 적혀 있어도 unsupported입니다.\n\
         - withdrawn: 그렇게 말했지만 대목 안에서 거두거나 바꿨다.\n\
         owner_stated: 항목에 담당이 있다면 그 사람이 맡는다는 것이 대목에서 분명한가(담당이 없으면 true). due_stated: 항목에 기한이 있다면 그 기한이 대목에 나오는가(기한이 없으면 true). doubt: partly일 때 분명하지 않은 것 하나 — who(누가 할지), when(기한), decided(정한 것인지), differs(말한 내용과 조금 다름), number(금액이나 숫자), subject(다른 현장·다른 사람 이야기), other. 그 밖에는 none.\n\
         2. pairs: 같은 것을 두고 다르게 말하는 것 같은 두 항목(P번호)마다 — later(나중 말이 앞의 말을 바꿨다), earlier(앞에서 정한 것이 그대로이고 나중 것은 다시 물어본 것이거나 다른 이야기), both(서로 다른 것이라 둘 다 맞다), unclear(대목만으로는 알 수 없다).\n\
         3. tasks: 할 일 갈래의 항목을 약속 하나에 한 묶음(ids, 항목 번호)으로 모읍니다. 같은 약속이 여러 번 나왔으면 한 묶음이고, 첫 번호는 그 약속을 가장 잘 적은 것입니다. promise: 회의가 끝난 뒤 누군가 실제로 해야 하는 약속이면 true, 회의 중에 이미 한 일이나 지나가며 한 말, 가벼운 안내는 false. owner: owners 목록에서만 고르고, 근거가 된 말을 한 사람이 이름으로 적혀 있고 자기가 하겠다고 했으면 그 사람, 알 수 없으면 약속한 쪽, 그것도 모르면 빈 문자열. weight: 3은 돈·일정·계약·고객의 결정, 2는 실제로 해야 하는 작업, 1은 가벼운 안내·추천. 할 일 갈래의 모든 번호가 한 묶음에 들어가야 합니다.\n\
         4. missed: '빠졌을 수 있는 줄' 가운데 회의록에 꼭 있어야 할 할 일이나 정한 것이 있으면, 그 줄 번호(line)와 함께 적습니다. 위 항목에 이미 있는 것은 넣지 않습니다. 없으면 비웁니다. 많아야 {MOST_FOUND}개.\n\
         5. summary: 누구와 무엇을 이야기했고 결론이 무엇인지, 사람이 말하듯 자연스러운 한 문장(100자 안쪽). 항목에 있는 내용만 쓰고 '~했다', '~하기로 했다'처럼 끝냅니다.\n\
         6. title: 이 녹음을 한눈에 알아볼 제목, 20자 안쪽. 날짜는 넣지 않습니다.\n\
         7. story: 회의가 어떻게 시작했고, 무엇을 이야기했고, 어디서 의견이 갈렸고, 어떻게 정리됐는지를 {}로 씁니다. 회의에서 다룬 주제마다 한 부분이고, 긴 회의는 부분이 많습니다. 문장은 '~했다'처럼 평서문으로 끝냅니다. 문장마다 근거 항목 번호(items)를 적고, supported가 아닌 항목은 쓰지 않습니다. 숫자, 금액, 날짜, 이름은 항목에 적힌 그대로 씁니다.{}",
        story_size(talk_ms(input)),
        match &feedback_rules {
            Some((feedback, _, _)) => format!(
                "\n8. feedback: 아래 안내대로 상담 피드백을 씁니다. 점마다 근거 항목 번호(items)를 적습니다.\n{feedback}"
            ),
            None => String::new(),
        }
    );
    let mut user = format!(
        "녹음 종류: {}\nowners: {}\n",
        template.name,
        if owners.is_empty() {
            "(없음)".to_string()
        } else {
            owners.join(", ")
        }
    );
    if !input.recorded_on.is_empty() {
        user.push_str(&format!("녹음한 날: {}\n", input.recorded_on));
    }
    if let Some((_, _, talk)) = &feedback_rules {
        user.push_str(&format!("말하기 측정: {talk}\n"));
    }
    user.push_str(&format!("\n항목:\n{listing}"));
    if !pair_listing.is_empty() {
        user.push_str(&format!(
            "\n같은 것을 두고 다르게 말하는 것 같은 쌍:\n{pair_listing}"
        ));
    }
    if !missed_listing.is_empty() {
        user.push_str(&format!("\n빠졌을 수 있는 줄:\n{missed_listing}"));
    }

    let keys: Vec<&str> = template.sections.iter().map(|s| s.key.as_str()).collect();
    let mut properties = serde_json::Map::new();
    properties.insert(
        "verdicts".into(),
        json!({
            "type": "array",
            "items": {
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "verdict": { "type": "string", "enum": ["supported", "partly", "unsupported", "withdrawn"] },
                    "owner_stated": { "type": "boolean" },
                    "due_stated": { "type": "boolean" },
                    "doubt": { "type": "string", "enum": ["none", "who", "when", "decided", "differs", "number", "subject", "other"] }
                },
                "required": ["id", "verdict", "owner_stated", "due_stated", "doubt"],
                "additionalProperties": false
            }
        }),
    );
    properties.insert(
        "pairs".into(),
        json!({
            "type": "array",
            "items": {
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "verdict": { "type": "string", "enum": ["later", "earlier", "both", "unclear"] }
                },
                "required": ["id", "verdict"],
                "additionalProperties": false
            }
        }),
    );
    properties.insert(
        "tasks".into(),
        json!({
            "type": "array",
            "items": {
                "type": "object",
                "properties": {
                    "ids": { "type": "array", "items": { "type": "integer" } },
                    "promise": { "type": "boolean" },
                    "owner": { "type": "string" },
                    "weight": { "type": "integer" }
                },
                "required": ["ids", "promise", "owner", "weight"],
                "additionalProperties": false
            }
        }),
    );
    properties.insert(
        "missed".into(),
        json!({
            "type": "array",
            "items": {
                "type": "object",
                "properties": {
                    "line": { "type": "integer" },
                    "section": { "type": "string", "enum": keys },
                    "text": { "type": "string" },
                    "owner": { "type": "string" },
                    "due": { "type": "string" }
                },
                "required": ["line", "section", "text", "owner", "due"],
                "additionalProperties": false
            }
        }),
    );
    properties.insert("summary".into(), json!({ "type": "string" }));
    properties.insert("title".into(), json!({ "type": "string" }));
    properties.insert(
        "story".into(),
        json!({
            "type": "object",
            "properties": {
                "parts": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "title": { "type": "string" },
                            "sentences": {
                                "type": "array",
                                "items": {
                                    "type": "object",
                                    "properties": {
                                        "text": { "type": "string" },
                                        "items": { "type": "array", "items": { "type": "integer" } }
                                    },
                                    "required": ["text", "items"],
                                    "additionalProperties": false
                                }
                            }
                        },
                        "required": ["title", "sentences"],
                        "additionalProperties": false
                    }
                }
            },
            "required": ["parts"],
            "additionalProperties": false
        }),
    );
    if let Some((_, schema, _)) = &feedback_rules {
        properties.insert("feedback".into(), schema.clone());
    }
    let required: Vec<String> = properties.keys().cloned().collect();
    let schema = json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false
    });
    info!(
        "Finishing the minutes: {} of {} items, {} pairs, {} lines that may be missed, {} characters",
        cited.len(),
        entries.len(),
        pairs.len(),
        around.missed.len(),
        system.chars().count() + user.chars().count()
    );
    match ask_as(input, Kind::Finish, &system, &user, &schema) {
        Ok(answer) => apply(
            template, entries, &cited, &pairs, &owners, &listing, around, make, &answer,
        ),
        Err(e) => {
            warn!("Could not finish the minutes ({e:#}); keeping them as read, not checked");
            for (key, entry) in entries.iter_mut() {
                if commits(template, key) || key == SITE_SECTION {
                    push_reason(entry, CheckReason::Unchecked);
                }
            }
            Finished::default()
        }
    }
}

/// Makes the finishing answer so. `cited` are the items as they were put
/// to it, by number from 1; `pairs` the pairs of them that may disagree.
#[allow(clippy::too_many_arguments)]
pub(super) fn apply(
    template: &Template,
    entries: &mut Vec<(String, Entry)>,
    cited: &[(String, Entry)],
    pairs: &[(usize, usize)],
    owners: &[String],
    listing: &str,
    around: &Around<'_>,
    make: &dyn Fn(Said) -> Option<Item>,
    answer: &Value,
) -> Finished {
    let position =
        |entries: &[(String, Entry)], id: &str| entries.iter().position(|(_, e)| e.id == id);
    let mut gone: HashSet<String> = HashSet::new();

    // 1. The verdicts: what the lines do not back goes, doubts are marked.
    let results: Vec<Value> = answer
        .get("verdicts")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|result| {
            let mut result = result.clone();
            if result.get("verdict").and_then(Value::as_str) == Some("withdrawn") {
                result["verdict"] = json!("unsupported");
            }
            result
        })
        .collect();
    let verdicts = read_verdicts(&json!({ "results": results }));
    let checked_ids: HashSet<&str> = cited.iter().map(|(_, e)| e.id.as_str()).collect();
    for (number, (key, item)) in cited.iter().enumerate() {
        let Some(at) = position(entries, &item.id) else {
            continue;
        };
        match verdicts.get(&(number + 1)) {
            Some(verdict) => {
                if judge(&mut entries[at].1, verdict) {
                    gone.insert(item.id.clone());
                }
            }
            None if commits(template, key) || key == SITE_SECTION => {
                push_reason(&mut entries[at].1, CheckReason::Unchecked);
            }
            None => {}
        }
    }
    // Tasks and decisions too many to be put to it are not checked.
    for (key, entry) in entries.iter_mut() {
        if !checked_ids.contains(entry.id.as_str())
            && (commits(template, key) || key == SITE_SECTION)
        {
            push_reason(entry, CheckReason::Unchecked);
        }
    }

    // 2. What disagrees: the later word stands.
    let pair_verdicts: BTreeMap<usize, String> = answer
        .get("pairs")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|result| {
            Some((
                result.get("id")?.as_u64()? as usize,
                result.get("verdict")?.as_str()?.to_string(),
            ))
        })
        .collect();
    let mut unsettled = unanswered(pairs.len(), &pair_verdicts);
    for (number, &(earlier, later)) in pairs.iter().enumerate() {
        let (a, b) = (&cited[earlier].1.id, &cited[later].1.id);
        if gone.contains(a) || gone.contains(b) {
            continue;
        }
        match pair_verdicts.get(&(number + 1)).map(String::as_str) {
            Some("later") => {
                gone.insert(a.clone());
            }
            Some("earlier") => {
                gone.insert(b.clone());
            }
            Some("unclear") => {
                for id in [a, b] {
                    if let Some(at) = position(entries, id) {
                        push_reason(&mut entries[at].1, CheckReason::Conflicting);
                    }
                }
            }
            Some(_) => {}
            None => unsettled = true,
        }
    }
    if unsettled {
        info!("Some pairs that may disagree got no answer; leaving them as written");
    }
    let before = entries.len();
    entries.retain(|(_, entry)| !gone.contains(&entry.id));
    let dropped = (before - entries.len()) as u32;

    // 3. The tasks: one per promise, with who does it.
    let task_ids: Vec<&str> = cited
        .iter()
        .filter(|(key, _)| {
            template
                .section(key)
                .is_some_and(|s| s.kind == SectionKind::Actions)
        })
        .map(|(_, entry)| entry.id.as_str())
        .collect();
    let mut tasks: Vec<usize> = task_ids
        .iter()
        .filter_map(|id| position(entries, id))
        .collect();
    // Tasks that were not put to it stay, each on its own.
    for (at, (key, entry)) in entries.iter().enumerate() {
        let task = template
            .section(key)
            .is_some_and(|s| s.kind == SectionKind::Actions);
        if task && !task_ids.contains(&entry.id.as_str()) {
            tasks.push(at);
        }
    }
    if !tasks.is_empty() {
        // Each group by its place in `tasks`, from 1, as `read_task_groups`
        // reads them.
        let place = |number: u64| -> Option<usize> {
            let id = &cited.get((number as usize).checked_sub(1)?)?.1.id;
            let at = position(entries, id)?;
            tasks.iter().position(|&t| t == at).map(|p| p + 1)
        };
        let groups: Vec<Value> = answer
            .get("tasks")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|group| {
                let ids: Vec<usize> = group
                    .get("ids")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_u64)
                    .filter_map(place)
                    .collect();
                let mut group = group.clone();
                group["ids"] = json!(ids);
                group
            })
            .collect();
        let mut groups = read_task_groups(&json!({ "groups": groups }), tasks.len());
        keep_weightiest(&mut groups, entries, &tasks);
        apply_task_groups(entries, &tasks, &groups, owners);
    }

    // 4. What the reads missed, resting on its line.
    let lines: HashSet<usize> = around.missed.iter().map(|(n, _)| *n).collect();
    let mut found = 0;
    for missed in answer
        .get("missed")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let text_of = |key: &str| {
            missed
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string()
        };
        let Some(line) = missed
            .get("line")
            .and_then(Value::as_u64)
            .map(|n| n as usize)
        else {
            continue;
        };
        if !lines.contains(&line) || found >= MOST_FOUND {
            continue;
        }
        let said = Said {
            section: text_of("section"),
            text: text_of("text"),
            owner: text_of("owner"),
            due: text_of("due"),
            lines: vec![line],
        };
        if said.text.is_empty() {
            continue;
        }
        if let Some(mut item) = make(said) {
            item.entry.id = new_entry_id();
            entries.push((item.section, item.entry));
            found += 1;
        }
    }
    if found > 0 {
        info!("The finishing request found {found} items the reads had missed");
        // A design choice found here is put in order as those of the reads
        // were: written one way, a liking never decided, one row an area.
        check_choices(entries);
        entries.sort_by_key(|(_, entry)| entry.sources.first().map_or(0, |s| s.ms));
    }

    // 5. The story and the feedback, on what still stands.
    let standing: Vec<bool> = cited
        .iter()
        .map(|(_, item)| {
            if gone.contains(&item.id) {
                return false;
            }
            let reasons = entries
                .iter()
                .find(|(_, e)| e.id == item.id)
                .map_or(&item.reasons, |(_, e)| &e.reasons);
            !reasons.iter().any(|r| DOUBTS_NOT_TOLD.contains(r))
        })
        .collect();
    let refs: Vec<&Entry> = cited.iter().map(|(_, e)| e).collect();
    let story = answer.get("story").map_or_else(Vec::new, |story| {
        finish_story(keep_standing(draft_story(story, &refs), &standing), &refs)
    });
    let feedback = template.feedback.then(|| {
        let titled: Vec<(&str, &Entry)> = cited
            .iter()
            .map(|(key, entry)| {
                (
                    template
                        .section(key)
                        .map_or(key.as_str(), |s| s.title.as_str()),
                    entry,
                )
            })
            .collect();
        let standing_ms: HashSet<u64> = cited
            .iter()
            .zip(&standing)
            .filter(|(_, stands)| **stands)
            .filter_map(|((_, entry), _)| entry.sources.first().map(|s| s.ms))
            .collect();
        let mut feedback = answer
            .get("feedback")
            .map(|answer| super::feedback::read(answer, &titled))
            .unwrap_or_default();
        for points in [
            &mut feedback.good,
            &mut feedback.improve,
            &mut feedback.missed_questions,
            &mut feedback.hesitations,
            &mut feedback.next_time,
        ] {
            points.retain_mut(|point| {
                point.sources.retain(|s| standing_ms.contains(&s.ms));
                !point.sources.is_empty()
            });
        }
        super::feedback::trim_times(&mut feedback);
        feedback
    });

    // 6. The summary line: a number no item has was made up.
    let text = |key: &str| {
        answer
            .get(key)
            .and_then(Value::as_str)
            .map(|text| text.trim().chars().take(300).collect::<String>())
            .unwrap_or_default()
    };
    let mut summary = text("summary");
    let known = digits_of(listing);
    if numbers_in(&summary)
        .iter()
        .any(|n| !known.contains(n.as_str()))
    {
        warn!("The summary states a number the items do not have; leaving it out");
        summary.clear();
    }
    let title: String = text("title").chars().take(40).collect();
    Finished {
        summary,
        title,
        story,
        feedback,
        dropped,
        checked: true,
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_help::*;
    use super::*;

    fn entry(text: &str, ms: u64) -> Entry {
        let mut entry = task(text, "", "", ms, vec![]);
        entry.id = new_entry_id();
        entry
    }

    /// #227: one answer does what the checker, reconciling, tidying the
    /// tasks, the summary and the story did, held to the same rules.
    #[test]
    fn the_finishing_answer_is_held_to_the_lines() {
        let transcript = transcript();
        let index = Index::new(&transcript);
        let template = consult();
        let mut entries = vec![
            (
                "our_tasks".to_string(),
                entry("신발장 도면 다시 그려 보내기", 11_000),
            ),
            (
                "our_tasks".to_string(),
                entry("도면 금요일까지 보내기", 11_000),
            ),
            ("our_tasks".to_string(), entry("현관 타일 바꾸기", 6_000)),
            ("budget".to_string(), entry("예산 4,500만 원", 6_000)),
            ("budget".to_string(), entry("예산 5,000만 원", 16_000)),
        ];
        let cited = entries.clone();
        let pairs = vec![(3, 4)];
        let missed = vec![(
            2,
            "[00:00:06] 화자 2: 예산은 4,500만 원 안쪽으로".to_string(),
        )];
        let around = Around {
            index: &index,
            transcript: &transcript,
            missed: &missed,
            people: &[],
        };
        let made = std::cell::Cell::new(0);
        let make = |said: Said| -> Option<Item> {
            made.set(made.get() + 1);
            Some(item(&said.section, &said.text, 1, 6_000))
        };
        let answer = json!({
            "verdicts": [
                {"id": 1, "verdict": "supported", "owner_stated": true, "due_stated": true, "doubt": "none"},
                {"id": 2, "verdict": "partly", "owner_stated": true, "due_stated": false, "doubt": "when"},
                {"id": 3, "verdict": "unsupported", "owner_stated": true, "due_stated": true, "doubt": "none"},
                {"id": 4, "verdict": "supported", "owner_stated": true, "due_stated": true, "doubt": "none"}
            ],
            "pairs": [{"id": 1, "verdict": "later"}],
            "tasks": [{"ids": [1, 2], "promise": true, "owner": "우리(상담 담당)", "weight": 3}],
            "missed": [
                {"line": 2, "section": "decisions", "text": "예산 안쪽으로 맞추기", "owner": "", "due": ""},
                {"line": 2, "section": "choices", "text": "주방 — 정함: 1번 (고객은 1번 선호)", "owner": "", "due": ""},
                {"line": 40, "section": "decisions", "text": "없는 줄", "owner": "", "due": ""}
            ],
            "summary": "도면을 다시 보내기로 하고 예산은 9,999만 원으로 했다.",
            "title": "신발장 상담",
            "story": {"parts": [
                {"title": "도면", "sentences": [
                    {"text": "도면을 다시 보내기로 했다.", "items": [1]},
                    {"text": "현관 타일을 바꾸기로 했다.", "items": [3]},
                    {"text": "예산은 처음 이야기와 달랐다.", "items": [4]}
                ]}
            ]}
        });
        let owners = vec!["우리(상담 담당)".to_string()];
        let done = apply(
            &template,
            &mut entries,
            &cited,
            &pairs,
            &owners,
            "",
            &around,
            &make,
            &answer,
        );
        assert!(done.checked);
        let texts: Vec<&str> = entries.iter().map(|(_, e)| e.text.as_str()).collect();
        // Not said: gone. The earlier budget: replaced by the later word.
        assert!(!texts.contains(&"현관 타일 바꾸기"));
        assert!(!texts.contains(&"예산 4,500만 원"));
        assert!(texts.contains(&"예산 5,000만 원"));
        // One promise told twice is one task, with both times... and its
        // doubt, and the owner offered.
        let tasks: Vec<&Entry> = entries
            .iter()
            .filter(|(key, _)| key == "our_tasks")
            .map(|(_, e)| e)
            .collect();
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].owner, "우리(상담 담당)");
        assert!(tasks[0].reasons.contains(&CheckReason::DueUnclear));
        // Found among the lines that may be missed; not from a line that
        // was not offered.
        assert_eq!(made.get(), 2);
        assert!(texts.contains(&"예산 안쪽으로 맞추기"));
        // A design choice it found is checked as the reads' are (#239):
        // a liking is not written as decided.
        assert!(texts.contains(&"주방 — 미정: 정하지 않음, 1번 (고객은 1번 선호)"));
        assert_eq!(done.dropped, 2);
        // A number no item has: no summary line.
        assert!(done.summary.is_empty());
        assert_eq!(done.title, "신발장 상담");
        // The story tells only what stands.
        assert_eq!(done.story.len(), 1);
        assert_eq!(done.story[0].text, "도면을 다시 보내기로 했다.");
    }

    /// #256: a meeting past two hours puts more items to the request, so
    /// its story has more to tell; one request still.
    #[test]
    fn a_longer_meeting_puts_more_items_to_the_one_request() {
        let h = 3_600_000;
        assert_eq!(most_items(h), MOST_ITEMS);
        assert_eq!(most_items(2 * h), MOST_ITEMS);
        assert_eq!(most_items(3 * h), 85);
        assert_eq!(most_items(4 * h), 110);
        assert_eq!(most_items(6 * h), 110);
        let template = consult();
        let entries: Vec<(String, Entry)> = (0..120)
            .map(|n| {
                (
                    "requests".to_string(),
                    entry(&format!("항목 {n}"), n * 1_000),
                )
            })
            .collect();
        let sizes = vec![250; entries.len()];
        assert_eq!(
            chosen(&template, &entries, &sizes, most_items(4 * h)).len(),
            110
        );
        assert_eq!(
            chosen(&template, &entries, &sizes, MOST_ITEMS).len(),
            MOST_ITEMS
        );
    }

    #[test]
    fn tasks_and_decisions_come_first_when_not_all_fit() {
        let template = consult();
        let entries: Vec<(String, Entry)> = (0..80)
            .map(|n| {
                let key = if n % 4 == 0 { "our_tasks" } else { "requests" };
                (key.to_string(), entry(&format!("항목 {n}"), n * 1_000))
            })
            .collect();
        let sizes = vec![400; entries.len()];
        let picked = chosen(&template, &entries, &sizes, MOST_ITEMS);
        assert!(picked.len() <= MOST_ITEMS);
        assert!(picked.iter().map(|&at| sizes[at]).sum::<usize>() <= FINISH_CHARS);
        // Every task is in, and they are in the order they were said.
        assert_eq!(
            picked
                .iter()
                .filter(|&&at| entries[at].0 == "our_tasks")
                .count(),
            20
        );
        assert!(picked.windows(2).all(|w| w[0] < w[1]));
    }
}
