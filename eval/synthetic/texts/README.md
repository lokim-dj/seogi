# 가져오기 시험용 받아쓴 글

다른 앱이 받아쓴 글을 가져올 때(#216)의 시험 글입니다. 모두 지어낸 내용이며 실제 사람·회사·현장과 무관합니다.

- `clova_note.txt`: 네이버 클로바노트 텍스트 내보내기와 같은 꼴(제목, 날짜·길이, 참석자, 그 아래 `화자 시각` 줄과 말, 맨 끝 줄의 `clovanote.naver.com`). 말은 `../scripts/consult_3spk.txt` 에서 왔습니다.
- `clova_split.txt`: 두 사람(1 실장, 2 고객)이 나눈 상담인데 클로바가 화자를 열 명으로 잘게 나눈 꼴(#224). 작은 화자가 실제로 누구인지는 `src/seogi/lib/tidy.test.ts` 에 적혀 있습니다(참석자 10 은 두 사람 사이에 한 번 나와 알 수 없음).
- `plain.txt`: 화자도 시각도 없는 평범한 메모.

`src-tauri/src/seogi/text_in.rs` 의 시험이 이 글을 읽고, `src/seogi/lib/tidy.test.ts` 가 말한 사람 정리 추천을 이 글로 시험합니다.
