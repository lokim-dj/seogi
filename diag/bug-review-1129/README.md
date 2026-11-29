# 버그 원인 검토 (11/29): 빨간 시험

진단만 했습니다. 고친 것은 없습니다. 이 가지(branch)는 합치지 않습니다.

전체 크레이트의 Rust 시험은 macOS CI에서만 돌고, 그 CI는 이 가지에 올린 것으로는 돌지 않습니다. 클라우드 세션에는 Android SDK도 없습니다. 그래서 고리마다 따로 돌아가는 작은 프로젝트를 만들었습니다. 각 프로젝트에는 main(43a9f95)의 함수를 그대로 옮겨 두었고, 손을 댄 곳은 각 파일 머리에 적어 두었습니다. 시험은 모두 실패합니다(빨간색).

| 폴더 | 돌리는 법 | 관련 이슈 |
| --- | --- | --- |
| `computer-rust/` | `cargo test` (9개 중 8개 실패, `failing-output.txt`) | 마이크 끊김 줄, 한 구간 실패, 날짜 두 번(#82), 캘린더(#69) |
| `phone-kotlin/` | `gradle test` (3개 실패, `failing-output.txt`) | 엔진이 죽은 뒤 첫 문장, 멈춘 엔진(#96), 삼성 노트 순서(#92) |
| `drive-folder-kotlin/` | `gradle test` | 폰과 컴퓨터가 서로 다른 서기 폴더를 씀(#67) |
| `settings-rust/` | `cargo test` | 배너에서 끈 알림이 되살아남; `trace-phone-edits-race.txt`는 코드 경로만 따라간 기록 |

`in-crate/`, `repo-form*` 파일은 같은 시험을 실제 저장소에 넣을 때의 모양입니다. 고치는 PR이 이 파일들을 가져가 쓰면 됩니다.
