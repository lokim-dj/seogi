// Korean particles after a word that changes: 을/를, 이/가, 은/는, 와/과,
// 으로/로, 이에요/예요, 이라/라. Chosen from how the word's last syllable sounds
// (whether it ends in a final consonant, 받침), so a line reads
// "'마이크 테스트'를 휴지통으로 옮겼어요", not "'마이크 테스트'을(를)".
//
// In a Korean string the particle is written as a format of the word it
// follows: "'{{title}}'{{title, 을를}} 휴지통으로 옮겼어요". The pairs are
// registered on i18next by `addParticleFormats`.

/** Which pair, named by both of its forms as Korean usually lists them. */
export type Pair =
  | "을를"
  | "이가"
  | "은는"
  | "와과"
  | "으로"
  | "이에요"
  | "이라";

const FORMS: Record<Pair, [after: string, open: string, both: string]> = {
  을를: ["을", "를", "을(를)"],
  이가: ["이", "가", "이(가)"],
  은는: ["은", "는", "은(는)"],
  와과: ["과", "와", "와(과)"],
  으로: ["으로", "로", "(으)로"],
  이에요: ["이에요", "예요", "(이)에요"],
  이라: ["이라", "라", "(이)라"],
};

export const PAIRS = Object.keys(FORMS) as Pair[];

// Final consonants, as Hangul counts them (0 is none).
const NONE = 0;
const RIEUL = 8; // ㄹ: takes 로, not 으로
const SOME = 1; // any other: ㄱ stands for them all

/** How digits are read at the end of a number: 1 일, 3 삼, 6 육, 7 칠,
 *  8 팔; 2 이, 4 사, 5 오, 9 구 end open. */
const DIGIT: Record<string, number> = {
  "1": RIEUL,
  "2": NONE,
  "3": SOME,
  "4": NONE,
  "5": NONE,
  "6": SOME,
  "7": RIEUL,
  "8": RIEUL,
  "9": NONE,
};

/** Latin letters said by their names (an abbreviation like PDF, a key like
 *  R): 엘, 엠, 엔 and 알 end in a consonant; the rest end open. */
const LETTER: Record<string, number> = { L: RIEUL, M: SOME, N: SOME, R: RIEUL };

/**
 * The final consonant of how `word` ends: 0 for none, 8 for ㄹ, another
 * number for the rest; null when there is nothing to tell by (empty, or
 * only marks and symbols). Quotes, brackets and punctuation at the end are
 * skipped: "회의 (2차)" is judged by 차.
 */
export function finalOf(word: string): number | null {
  // A percent sign is read aloud, 퍼센트, which ends open: "50%를".
  if (/%[^0-9A-Za-z가-힣]*$/u.test(word)) return NONE;
  const text = word.replace(/[^0-9A-Za-z가-힣]+$/u, "");
  const last = text.slice(-1);
  if (!last) return null;

  const code = last.charCodeAt(0) - 0xac00;
  if (code >= 0 && code <= 11171) return code % 28;

  if (/[0-9]/.test(last)) {
    // A number ending in 0 ends in a consonant however it is read: 영, 십,
    // 백, 천, 만.
    return last === "0" ? SOME : DIGIT[last];
  }

  const letters = /[A-Za-z]+$/.exec(text)?.[0] ?? "";
  // A letter alone or a short abbreviation (PDF, HTML) is said letter by
  // letter; a longer word in capitals (SLACK) is still a word.
  if (
    letters.length === 1 ||
    (letters.length <= 4 && letters === letters.toUpperCase())
  ) {
    return LETTER[last.toUpperCase()] ?? NONE;
  }
  // A word, as it is usually written in Korean.
  const end = letters.toLowerCase();
  // Excel 엑셀; Google 구글, Apple 애플; Whale 웨일, Mobile 모바일.
  if (/(l|le)$/.test(end)) return RIEUL;
  // Zoom 줌, Notion 노션, Slack 슬랙; a silent e after m or n: iPhone 아이폰.
  // A doubled p and -lk close it too: App 앱, WhatsApp 왓츠앱, KakaoTalk 카카오톡.
  if (/(m|n|ng|ck|pp|lk|[aeiou][mn]e)$/.test(end)) return SOME;
  // A stop after one short vowel closes the syllable: Mac 맥, chat 챗, web 웹,
  // and so do -ook and -ech: MacBook 맥북, Logitech 로지텍. After a long
  // vowel or another consonant it gets its own 으: meet 미트, test 테스트,
  // word 워드; so does hub: GitHub 깃허브.
  if (/hub$/.test(end)) return NONE;
  if (/((^|[^aeiou])[aeiou][bckpt]|ook|ech)$/.test(end)) return SOME;
  return NONE;
}

/** The particle of `pair` that goes after `word`: "를" after "테스트".
 *  Both forms, as Korean writes them when it cannot tell ("을(를)"), only
 *  when the word gives nothing to tell by. */
export function particle(word: string, pair: Pair): string {
  const [after, open, both] = FORMS[pair];
  const final = finalOf(word);
  if (final === null) return both;
  if (pair === "으로") return final === NONE || final === RIEUL ? open : after;
  return final === NONE ? open : after;
}

/** `word` with its particle: "테스트를", "회장님으로". */
export function withParticle(word: string, pair: Pair): string {
  return `${word}${particle(word, pair)}`;
}

/** Something particle formats can be added to: i18next's formatter. */
interface Formats {
  add(name: string, format: (value: unknown) => string): void;
}

/** Lets Korean strings write "{{title, 을를}}": the particle for `title`. */
export function addParticleFormats(formatter: Formats | undefined): void {
  for (const pair of PAIRS) {
    formatter?.add(pair, (value) => particle(String(value ?? ""), pair));
  }
}
