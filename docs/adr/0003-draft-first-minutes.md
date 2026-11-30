# Long meetings: a few large reads, a draft as they come, one finishing request

Decided by: maintainer · 2026-11-30 (#227, the decision comment of 11/30 23:25 after two design reviews). It replaces this record's first version (Decided by: agent, the same day), which showed a draft and then ran the window by window minutes behind it.

**Who it is for.** Most people who use Seogi have no API credit, only a ChatGPT plan with the codex tool, and their meetings are two to three hours long. A meeting of 2 h 50 min took over 50 minutes and 57 codex requests the old way, enough to run into a plan's allowance. With a model elsewhere (codex or Claude Code signed in, or an API key), the minutes are now written like this:

1. **Read.** The transcript is cut where the speaker changes into parts of about 25,000 characters (about an hour; two parts for two hours, three for three), eight lines shared across each cut. Every line of speech carries its number, the same in every part. The model answers `{summary, items: [{section, text, owner, due, lines}]}` with one to three line numbers per item and no quotes: the quote and the time are copied from those lines by the machine, so they cannot be made up. At most 30 items a part; a part that gives 30 is marked as one that may miss some. The first read also gives the kind of meeting (when none was given), a title, and speakers' names, each kept only when the name is on the line given for it.
2. **Draft.** After each part the minutes so far are shown as a draft, with the stretch read so far ("00:00~58:00 정리됨"). What the user ticks, changes, takes out or adds on it stays (`Minutes::carry_from_draft`), from one part's draft to the next and into the minutes. Minutes being written again keep the old ones until the new ones are done (#157); no draft replaces them.
3. **Machine checks**, no model: the numbers of an item in its lines, unsure speech, said after the meeting ended, someone else's story, numbers that disagree (`mark_disagreements`, `mark_sums`), who does a task by the words of its line (`owners_by_name`), items saying the same thing merged. A speaker's number ("화자 3", "참석자 12") is never an owner.
4. **What may be missing.** Up to 20 lines that sound like a promise (a deed of one's own for later, "…까지", an amount or a date) that no item rests on are gathered by the machine.
5. **Finish, one request.** The items that passed (at most 60, tasks and decisions first, about 18,000 characters with the two lines on each side of the first two places each was said), the pairs that may disagree and the lines of step 4 are sent at once; the answer gives a verdict on each item (supported, partly, unsupported, withdrawn), which of each pair stands, the tasks grouped one per promise with an owner from those offered, items found among the lines of step 4 (each resting on its line), a title, the one-line summary, the story, and for a consultation the feedback. That is what the checker's batches, reconciling, tidying the tasks, the summary and the story did in five or more requests. The story and the feedback rest only on items that still stand, compared by number by machine (in place of the request that checked them against the recording).

**Budget.** A three-hour meeting is four requests; the job may send its parts, the finishing request and one more, counting a request sent again and a model the tool refused and replaced. One request at a time. A request whose tool shows no sign of work for 90 s (codex: no event from `codex exec --json` but a reconnection; Claude Code: no streamed token) is stopped with what it started and sent once more within the same limits; a part that fails twice is marked as not read, said in red above the minutes, and the rest is finished. When the finishing request fails twice the minutes stand as read, the tasks and decisions marked as not checked.

**Codex is asked lightly.** `--ignore-user-config` (the tools and servers the user connected to codex for their own work are not started for each request; codex still signs in from its folder), `--ephemeral` (the session is not saved), `--json` with reasoning summaries on (events to watch and to log: start, first item, end, tokens, reconnections). A codex too old for these options is asked the plain way, watched only for its time in all.

**Logged** for every job: requests sent, characters out and back, tokens where the tool says, requests stopped; for every codex request its event times and reconnections, to find where the ten-minute stalls of the maintainer's log come from.

**A model on this computer** (Ollama, a local server) reads little at a time and costs nothing per request: it keeps the window by window way (3,500 characters a window, the checker in batches, the separate steps), with no draft.

Turned down:

- Making the checked minutes from one request over the whole transcript: a model that reads three hours at once drops the middle and merges things.
- The first version of this record: a draft first, then the old windows, checker and steps behind it. Faster to read, but still 25–30 requests for three hours and the transcript read twice.
- Several requests at once on one plan: that is when the slow requests came.
- Quotes copied by the model: they had to be looked up and could be retyped; line numbers cannot point at words not said.

Can be checked again with `eval/long_minutes.py` (calls, characters, and tasks caught and made up in the first, middle and last third) and `eval/minutes.py`.
