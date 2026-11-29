// Run with: bun src/lib/particles.test.ts

import assert from "node:assert/strict";
import i18next from "i18next";
import { addParticleFormats, particle, withParticle } from "./particles";

// Hangul: by the last syllable's final consonant.
assert.equal(withParticle("마이크 테스트", "을를"), "마이크 테스트를");
assert.equal(withParticle("주간 회의", "을를"), "주간 회의를");
assert.equal(withParticle("착공일", "을를"), "착공일을");
assert.equal(withParticle("회장님", "이가"), "회장님이");
assert.equal(withParticle("지우", "이가"), "지우가");
assert.equal(withParticle("회장님", "은는"), "회장님은");
assert.equal(withParticle("지우", "은는"), "지우는");
assert.equal(withParticle("회장님", "와과"), "회장님과");
assert.equal(withParticle("지우", "와과"), "지우와");
assert.equal(withParticle("지우", "이에요"), "지우예요");
assert.equal(withParticle("회장님", "이에요"), "회장님이에요");
assert.equal(withParticle("서기 녹음 키", "이라"), "서기 녹음 키라");
assert.equal(withParticle("Handy 도 쓰는 중", "이라"), "Handy 도 쓰는 중이라");
// 으로/로: ㄹ takes 로 as an open syllable does.
assert.equal(withParticle("하늘", "으로"), "하늘로");
assert.equal(withParticle("지우", "으로"), "지우로");
assert.equal(withParticle("회장님", "으로"), "회장님으로");

// Marks at the end do not count: the word inside them does.
assert.equal(particle("회의 (2차)", "을를"), "를");
assert.equal(particle("「착공일」", "을를"), "을");
assert.equal(particle("견적서!", "이가"), "가");

// Digits as read in Korean.
assert.equal(withParticle("말한 사람 3", "으로"), "말한 사람 3으로");
assert.equal(withParticle("말한 사람 2", "으로"), "말한 사람 2로");
assert.equal(withParticle("1", "으로"), "1로"); // 일로
assert.equal(withParticle("7", "이가"), "7이"); // 칠이
assert.equal(withParticle("0.1.19", "이가"), "0.1.19가"); // 구가
assert.equal(withParticle("0.1.20", "이가"), "0.1.20이"); // 이십이
assert.equal(withParticle("08:14", "을를"), "08:14를"); // 십사를
assert.equal(withParticle("08:10", "을를"), "08:10을"); // 십을
assert.equal(withParticle("Sonnet 5.5", "은는"), "Sonnet 5.5는");
assert.equal(withParticle("3.2 GB", "을를"), "3.2 GB를"); // 비를

// Letters said by name: an abbreviation, a key.
assert.equal(withParticle("PDF", "을를"), "PDF를");
assert.equal(withParticle("ChatGPT", "으로"), "ChatGPT로");
assert.equal(withParticle("Control+Option+R", "을를"), "Control+Option+R을"); // 알을
assert.equal(withParticle("Control+Option+R", "으로"), "Control+Option+R로");
assert.equal(withParticle("HTML", "이가"), "HTML이"); // 엘이
assert.equal(withParticle("CRM", "으로"), "CRM으로"); // 엠으로

// English words, as Korean usually writes them.
assert.equal(withParticle("Excel", "으로"), "Excel로"); // 엑셀로
assert.equal(withParticle("Zoom", "으로"), "Zoom으로"); // 줌으로
assert.equal(withParticle("Notion", "이가"), "Notion이"); // 노션이
assert.equal(withParticle("Slack", "을를"), "Slack을"); // 슬랙을
assert.equal(withParticle("Mac", "이가"), "Mac이"); // 맥이
assert.equal(withParticle("Google", "으로"), "Google로"); // 구글로
assert.equal(withParticle("Google", "을를"), "Google을"); // 구글을
assert.equal(withParticle("Apple", "이가"), "Apple이"); // 애플이
assert.equal(withParticle("Kite", "이가"), "Kite가"); // 카이트가
assert.equal(withParticle("Claude", "으로"), "Claude로"); // 클로드로
assert.equal(withParticle("Teams", "을를"), "Teams를"); // 팀즈를
assert.equal(withParticle("test", "을를"), "test를"); // 테스트를
assert.equal(withParticle("Meet", "이가"), "Meet가"); // 미트가
assert.equal(withParticle("Alex", "으로"), "Alex로"); // 알렉스로
assert.equal(withParticle("AirPods Pro", "으로"), "AirPods Pro로");
assert.equal(withParticle("iPhone", "이가"), "iPhone이"); // 아이폰이
assert.equal(withParticle("MacBook", "을를"), "MacBook을"); // 맥북을
assert.equal(withParticle("MacBook Pro", "으로"), "MacBook Pro로"); // 프로로
assert.equal(withParticle("Outlook", "으로"), "Outlook으로"); // 아웃룩으로
assert.equal(withParticle("Logitech", "을를"), "Logitech을"); // 로지텍을
assert.equal(withParticle("GitHub", "을를"), "GitHub를"); // 깃허브를
assert.equal(withParticle("Whale", "이가"), "Whale이"); // 웨일이
assert.equal(withParticle("Whale", "으로"), "Whale로"); // 웨일로
assert.equal(withParticle("App", "을를"), "App을"); // 앱을
assert.equal(withParticle("WhatsApp", "이가"), "WhatsApp이"); // 왓츠앱이
assert.equal(withParticle("KakaoTalk", "이가"), "KakaoTalk이"); // 카카오톡이
assert.equal(withParticle("진척 50%", "을를"), "진척 50%를"); // 퍼센트를
assert.equal(withParticle("'50%'", "이가"), "'50%'가");
assert.equal(withParticle("SLACK", "을를"), "SLACK을"); // 슬랙을

// Nothing to tell by: both forms, as Korean writes them when unsure.
assert.equal(particle("", "을를"), "을(를)");
assert.equal(particle("…", "으로"), "(으)로");

// Through i18next, as the screens use it.
const i18n = i18next.createInstance();
await i18n.init({
  lng: "ko",
  resources: {
    ko: {
      translation: {
        moved: "'{{title}}'{{title, 을를}} 휴지통으로 옮겼어요",
        apply: "'{{name}}'{{name, 으로}} 바꾸기",
      },
    },
  },
  interpolation: { escapeValue: false },
});
addParticleFormats(i18n.services.formatter);
assert.equal(
  i18n.t("moved", { title: "마이크 테스트" }),
  "'마이크 테스트'를 휴지통으로 옮겼어요",
);
assert.equal(
  i18n.t("moved", { title: "착공일" }),
  "'착공일'을 휴지통으로 옮겼어요",
);
assert.equal(i18n.t("apply", { name: "회장님" }), "'회장님'으로 바꾸기");
assert.equal(i18n.t("apply", { name: "Alex" }), "'Alex'로 바꾸기");

console.log("particles: ok");
