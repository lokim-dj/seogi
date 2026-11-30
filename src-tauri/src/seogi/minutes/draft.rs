//! The draft: the whole transcript read in one or a few large requests, so
//! that the minutes of a long meeting are there to read in minutes, while
//! they are written and checked line by line behind it (#227).
//!
//! What the draft says is held to what was said as far as a machine can
//! hold it without asking again: an item whose quote is not in the
//! transcript is left out, its time is the time of the line the quote was
//! found in, and the machine's marks (a number not in the line, speech the
//! model was unsure of, after the meeting ended, someone else's story) are
//! put on it. It is not put to the checker; that is what the minutes that
//! replace it are for, and the screen says it is a draft.

use super::*;

/// The most items one request of the draft gives: what was settled and who
/// does what, the rest left to the minutes.
const MOST_ITEMS: usize = 30;

/// Writes the draft: `Ok(None)` when `cancelled` was set along the way.
/// `progress` is told how many of the requests are done, of how many.
#[allow(clippy::too_many_arguments)]
pub(super) fn write(
    input: &Input<'_>,
    template: &Template,
    overview: &Overview,
    named: &Transcript,
    index: &Index<'_>,
    end_ms: Option<u64>,
    progress: &dyn Fn(usize, usize),
    cancelled: &AtomicBool,
) -> Result<Option<Minutes>> {
    let parts = windows(
        named,
        input.marks_ms,
        input.mark_notes,
        end_ms,
        input.gaps,
        sizes(input.provider).draft,
    );
    let of = parts.len();
    progress(0, of);
    let (answers, finished) = in_turns(
        &parts,
        &|| input.pace.at_once(input.provider),
        &|at, part: &Vec<Line>| {
            if cancelled.load(Ordering::Acquire) {
                return Err(anyhow!("cancelled"));
            }
            ask_part(input, template, part, at + 1, of)
        },
        &|done, answer: &Result<(String, Vec<RawItem>)>| {
            progress(done, of);
            !cancelled.load(Ordering::Acquire) && answer.is_ok()
        },
    );
    if cancelled.load(Ordering::Acquire) {
        return Ok(None);
    }
    let mut summaries: Vec<String> = Vec::new();
    let mut items: Vec<Item> = Vec::new();
    let mut dropped = 0u32;
    for answer in answers {
        let (summary, raws) = answer?;
        if !summary.is_empty() {
            summaries.push(summary);
        }
        for raw in raws {
            match check_item(raw, template, index, named) {
                Some(mut item) => {
                    if after_the_end(&item, index, end_ms) {
                        push_reason(&mut item.entry, CheckReason::AfterTheEnd);
                    }
                    mark_elsewhere(&mut item, template, index, named, input.customer);
                    items.push(item);
                }
                None => dropped += 1,
            }
        }
    }
    if !finished {
        return Err(anyhow!("the draft was not read to the end"));
    }
    let mut entries = compose(items).entries;
    mark_sums(&mut entries);
    owners_by_name(template, &mut entries, named, input.customer);
    dropped += keep_checks(template, &mut entries, MOST_CHECKS);
    for (_, entry) in &mut entries {
        entry.id = new_entry_id();
    }
    let to_check = entries.iter().filter(|(_, e)| e.needs_check()).count() as u32;
    Ok(Some(Minutes {
        template_id: template.id.clone(),
        template_name: template.name.clone(),
        title: overview.title.clone(),
        summary: summaries.join(" "),
        story: Vec::new(),
        feedback: None,
        sections: sections_of(template, &entries),
        // Looked up in the transcript, but not put to the checker.
        verified: 0,
        to_check,
        dropped,
        not_rechecked: false,
        written_by: llm::in_use(input.provider).label(),
        draft: true,
    }))
}

/// One request of the draft: the summary of its part, and its items.
fn ask_part(
    input: &Input<'_>,
    template: &Template,
    part: &[Line],
    number: usize,
    of: usize,
) -> Result<(String, Vec<RawItem>)> {
    let text: String = part.iter().map(|line| format!("{}\n", line.text)).collect();
    let sections: String = template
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
        .collect();
    let system = format!(
        "당신은 녹음을 받아 적은 글을 처음부터 끝까지 읽고 회의록 초안을 쓰는 서기입니다. 초안은 사람이 바로 훑어보고, 뒤에서 한 줄씩 다시 확인합니다.\n\n\
         {BASE_RULES}\n\n\
         이 녹음의 종류: {} — {}\n{}\n\n뽑을 갈래(section):\n{sections}\n\
         답하는 방법: summary에는 이 글에서 무엇을 이야기했고 무엇이 정해졌는지를 한 문장으로 씁니다. items에는 할 일과 정한 것을 먼저, 중요한 것만 많아야 {MOST_ITEMS}개를 받아쓴 글의 순서대로 넣습니다. time에는 근거가 된 줄 앞의 [시:분:초]를 그대로 적습니다.",
        template.name, template.description, template.guidance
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
        format!(" ({number}/{of})")
    } else {
        String::new()
    };
    user.push_str(&format!("\n받아쓴 글{whole}:\n{text}"));

    let keys: Vec<&str> = template.sections.iter().map(|s| s.key.as_str()).collect();
    let schema = json!({
        "type": "object",
        "properties": {
            "summary": { "type": "string" },
            "items": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "section": { "type": "string", "enum": keys },
                        "text": { "type": "string" },
                        "owner": { "type": "string" },
                        "due": { "type": "string" },
                        "quote": { "type": "string" },
                        "time": { "type": "string" }
                    },
                    "required": ["section", "text", "owner", "due", "quote", "time"],
                    "additionalProperties": false
                }
            }
        },
        "required": ["summary", "items"],
        "additionalProperties": false
    });
    let answer = ask_as(input, Kind::Draft, &system, &user, &schema)?;
    Ok(read_draft(&answer))
}

/// The summary and the items of one answer of the draft, at most
/// [`MOST_ITEMS`] of them.
fn read_draft(answer: &Value) -> (String, Vec<RawItem>) {
    let text_of = |item: &Value, key: &str| {
        item.get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string()
    };
    let summary = text_of(answer, "summary");
    let items = answer
        .get("items")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .map(|item| RawItem {
            section: text_of(item, "section"),
            text: text_of(item, "text"),
            owner: text_of(item, "owner"),
            due: text_of(item, "due"),
            near_ms: super::super::transcript::parse_clock(
                text_of(item, "time").trim_matches(|c| c == '[' || c == ']'),
            ),
            quote: text_of(item, "quote"),
        })
        .filter(|raw| !raw.text.is_empty())
        .take(MOST_ITEMS)
        .collect();
    (summary, items)
}

#[cfg(test)]
mod tests {
    use super::super::test_help::*;
    use super::*;

    #[test]
    fn a_draft_answer_is_read_with_its_times() {
        let answer = json!({
            "summary": "신발장 도면을 다시 보내기로 했다.",
            "items": [
                {"section": "actions", "text": "신발장 도면 다시 그려 보내기", "owner": "김서윤 실장",
                 "due": "금요일까지", "quote": "신발장 도면을 다시 그려서", "time": "[00:00:11]"},
                {"section": "actions", "text": "", "owner": "", "due": "", "quote": "", "time": ""}
            ]
        });
        let (summary, items) = read_draft(&answer);
        assert_eq!(summary, "신발장 도면을 다시 보내기로 했다.");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].near_ms, Some(11_000));
    }

    /// The draft is held to what was said like the minutes are: an item
    /// whose quote is not in the transcript does not get in.
    #[test]
    fn a_draft_item_rests_on_a_line_that_was_said() {
        let transcript = transcript();
        let index = Index::new(&transcript);
        let template = consult();
        let found = check_item(
            raw(
                "our_tasks",
                "신발장 도면 다시 그려 보내기",
                "",
                "금요일까지",
                "00:00:11",
                "신발장 도면을 다시 그려서 금요일까지",
            ),
            &template,
            &index,
            &transcript,
        );
        assert_eq!(found.map(|item| item.entry.sources[0].ms), Some(11_000));
        let made_up = check_item(
            raw(
                "our_tasks",
                "현관 타일 바꾸기",
                "",
                "",
                "00:00:11",
                "현관 타일을 바꾸기로",
            ),
            &template,
            &index,
            &transcript,
        );
        assert!(made_up.is_none());
    }
}
