import { describe, expect, it } from "vitest";
import { activeTagQuery, applyFormatCommand, applyMarkdownShortcut, applyTagSuggestion, continueListOnNewline } from "./markdownEdit";

const key = (code: string, opts: { metaKey?: boolean; ctrlKey?: boolean; shiftKey?: boolean; altKey?: boolean } = {}) => ({
  metaKey: false,
  ctrlKey: false,
  shiftKey: false,
  altKey: false,
  code,
  ...opts,
});

describe("applyMarkdownShortcut", () => {
  it("wraps and unwraps bold, italic, inline code, and strikethrough", () => {
    const bold = applyMarkdownShortcut("hello world", 6, 11, key("KeyB", { metaKey: true }));
    expect(bold).toEqual({ value: "hello **world**", start: 8, end: 13 });
    expect(applyMarkdownShortcut(bold!.value, bold!.start, bold!.end, key("KeyB", { metaKey: true }))).toEqual({
      value: "hello world",
      start: 6,
      end: 11,
    });

    const italic = applyMarkdownShortcut("привет", 0, 6, key("KeyI", { ctrlKey: true }));
    expect(italic).toEqual({ value: "*привет*", start: 1, end: 7 });

    const code = applyMarkdownShortcut("run cargo test", 4, 14, key("KeyE", { metaKey: true }));
    expect(code).toEqual({ value: "run `cargo test`", start: 5, end: 15 });

    const strike = applyMarkdownShortcut("old plan", 0, 3, key("KeyX", { metaKey: true, shiftKey: true }));
    expect(strike).toEqual({ value: "~~old~~ plan", start: 2, end: 5 });
  });

  it("inserts links intelligently for plain text, URLs, and collapsed carets", () => {
    expect(applyMarkdownShortcut("read docs", 5, 9, key("KeyK", { metaKey: true }))).toEqual({
      value: "read [docs](url)",
      start: 12,
      end: 15,
    });
    expect(applyMarkdownShortcut("https://kinige.app", 0, 18, key("KeyK", { ctrlKey: true }))).toEqual({
      value: "[](https://kinige.app)",
      start: 1,
      end: 1,
    });
    expect(applyMarkdownShortcut("see ", 4, 4, key("KeyK", { metaKey: true }))).toEqual({
      value: "see [](url)",
      start: 5,
      end: 5,
    });
  });

  it("ignores AltGr / unmodified keystrokes and preserves multi-span or bold+italic nesting", () => {
    expect(applyMarkdownShortcut("text", 0, 4, key("KeyB", { ctrlKey: true, altKey: true }))).toBeNull();
    expect(applyMarkdownShortcut("text", 0, 4, key("KeyB"))).toBeNull();
    // Italic inside bold wraps to ***word*** instead of stripping one `*` from `**`.
    expect(applyMarkdownShortcut("**word**", 2, 6, key("KeyI", { metaKey: true }))).toEqual({
      value: "***word***",
      start: 3,
      end: 7,
    });
    // Multi-span selection `**a** and **b**` wraps instead of breaking inner markers.
    expect(applyMarkdownShortcut("**a** and **b**", 0, 15, key("KeyB", { metaKey: true }))).toEqual({
      value: "****a** and **b****",
      start: 2,
      end: 17,
    });
  });
});

describe("continueListOnNewline", () => {
  it("continues bullet lists, checklists (unchecked), and numbered lists, and exits on empty marker", () => {
    expect(continueListOnNewline("- milk", 6, 6)).toEqual({ value: "- milk\n- ", start: 9, end: 9 });
    expect(continueListOnNewline("- ", 2, 2)).toEqual({ value: "", start: 0, end: 0 });

    expect(continueListOnNewline("  - [x] done", 12, 12)).toEqual({
      value: "  - [x] done\n  - [ ] ",
      start: 21,
      end: 21,
    });
    expect(continueListOnNewline("  - [ ] ", 8, 8)).toEqual({ value: "  ", start: 2, end: 2 });

    expect(continueListOnNewline("1. first", 8, 8)).toEqual({ value: "1. first\n2. ", start: 12, end: 12 });
    expect(continueListOnNewline("2. ", 3, 3)).toEqual({ value: "", start: 0, end: 0 });
  });

  it("does not trigger inside open code fences", () => {
    const text = "```\n- inside code";
    expect(continueListOnNewline(text, text.length, text.length)).toBeNull();
  });
});

describe("applyFormatCommand (slice 17)", () => {
  it("toggles line prefixes for bullet, checklist, and quote across multiple lines", () => {
    const bulleted = applyFormatCommand("one\ntwo", 0, 7, "bullet");
    expect(bulleted.value).toBe("- one\n- two");
    expect(applyFormatCommand(bulleted.value, 0, bulleted.value.length, "bullet").value).toBe("one\ntwo");

    const checked = applyFormatCommand("buy milk", 0, 8, "checklist");
    expect(checked.value).toBe("- [ ] buy milk");

    const quoted = applyFormatCommand("note", 0, 4, "quote");
    expect(quoted.value).toBe("> note");
  });

  it("wraps selection in fenced code blocks and inline markers", () => {
    const block = applyFormatCommand("let x = 1;", 0, 10, "codeBlock");
    expect(block.value).toBe("```\nlet x = 1;\n```");
    expect(block.value.slice(block.start, block.end)).toBe("let x = 1;");

    expect(applyFormatCommand("hello", 0, 5, "bold").value).toBe("**hello**");
    expect(applyFormatCommand("hello", 0, 5, "strike").value).toBe("~~hello~~");
  });
});

describe("tag autocomplete helpers (slice 17)", () => {
  it("detects active #tag queries including Cyrillic and ignores code fences or mid-word #", () => {
    expect(activeTagQuery("мысли #арх", 10)).toEqual({ start: 6, query: "арх" });
    expect(activeTagQuery("#", 1)).toEqual({ start: 0, query: "" });
    expect(activeTagQuery("email#notatag", 13)).toBeNull();
    expect(activeTagQuery("```\n#inside", 11)).toBeNull();
  });

  it("replaces active #query with #tag plus trailing space when needed", () => {
    expect(applyTagSuggestion("мысли #арх", 6, 10, "архитектура")).toEqual({
      value: "мысли #архитектура ",
      start: 19,
      end: 19,
    });
    expect(applyTagSuggestion("мысли #арх далее", 6, 10, "архитектура")).toEqual({
      value: "мысли #архитектура далее",
      start: 18,
      end: 18,
    });
    // Mid-word caret replaces the full tag token instead of leaving trailing fragments.
    expect(applyTagSuggestion("мысли #архтек далее", 6, 10, "архитектура")).toEqual({
      value: "мысли #архитектура далее",
      start: 18,
      end: 18,
    });
  });
});
