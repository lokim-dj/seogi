// Renaming a meeting after the fact (#238): its title becomes a box in
// place. Enter or a click elsewhere keeps the name, Escape leaves it as it
// was, and a box left empty keeps the old name. The backend renames the
// meeting's folder too, or later when the meeting is still being worked on.

import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { useTranslation } from "react-i18next";
import { commands } from "@/bindings";
import { NS } from "../i18n";
import { troubleText } from "../lib/trouble";
import { useSeogi } from "../store";

/** What a name typed in the box comes to: `null` keeps the old one (an
 *  empty box, or the same name). */
export function newTitle(typed: string, old: string): string | null {
  const title = typed.trim().replace(/\s+/g, " ");
  return title === "" || title === old.trim() ? null : title;
}

/** Saves a meeting's new name; resolves to the backend's error, or `null`
 *  once saved and the list and the open meeting are read again. */
export async function renameMeeting(
  id: string,
  title: string,
): Promise<string | null> {
  const result = await commands.seogiRenameMeeting(id, title);
  const { refreshMeetings, refreshDetail } = useSeogi.getState();
  await Promise.all([refreshMeetings(), refreshDetail()]);
  return result.status === "error" ? result.error : null;
}

/** The box a meeting's title turns into. `onDone` is called once the name
 *  is kept or left; a name that could not be saved says why under it. */
export function TitleField({
  id,
  initial,
  className = "",
  onDone,
}: {
  id: string;
  initial: string;
  className?: string;
  onDone: () => void;
}) {
  const { t } = useTranslation(NS);
  const [value, setValue] = useState(initial);
  const [trouble, setTrouble] = useState("");
  const box = useRef<HTMLInputElement | null>(null);
  // Enter, then the blur that follows when the box goes: kept once.
  const settled = useRef(false);

  useEffect(() => {
    box.current?.focus();
    box.current?.select();
  }, []);

  const keep = async () => {
    if (settled.current) return;
    settled.current = true;
    const title = newTitle(value, initial);
    if (title === null) {
      onDone();
      return;
    }
    const error = await renameMeeting(id, title);
    if (error) {
      const { key, values } = troubleText(error);
      setTrouble(t(key, values));
      settled.current = false;
      return;
    }
    onDone();
  };

  const leave = () => {
    settled.current = true;
    onDone();
  };

  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    // A Korean syllable still being put together takes Enter itself.
    if (event.nativeEvent.isComposing) return;
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      leave();
    } else if (event.key === "Enter") {
      event.preventDefault();
      void keep();
    }
  };

  return (
    <span className="grid min-w-0 w-full">
      <input
        ref={box}
        type="text"
        className={`ul a-rename ${className}`}
        aria-label={t("rename.label")}
        value={value}
        onChange={(event) => {
          setValue(event.target.value);
          setTrouble("");
        }}
        onKeyDown={onKeyDown}
        onBlur={() => void keep()}
        onClick={(event) => event.stopPropagation()}
      />
      {trouble ? (
        <span className="mt-1 text-[13px] rt" role="alert">
          {trouble}
        </span>
      ) : null}
    </span>
  );
}
