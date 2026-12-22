import { describe, expect, it } from "vitest";
import { activeSlashQuery, applyTemplateSuggestion, expandTemplateBody } from "./templateEdit";

describe("templateEdit", () => {
  it("detects /command at line start or after whitespace, never inside code fences or URLs", () => {
    expect(activeSlashQuery("/", 1)).toEqual({ start: 0, query: "" });
    expect(activeSlashQuery("/утр", 4)).toEqual({ start: 0, query: "утр" });
    expect(activeSlashQuery("Заметка /meet", 13)).toEqual({ start: 8, query: "meet" });
    expect(activeSlashQuery("https://example.com/path", 24)).toBeNull();
    expect(activeSlashQuery("```\n/morning", 12)).toBeNull();
  });

  it("expands {{date}}, {{time}}, and {{weekday}} placeholders in local time", () => {
    const fixed = new Date(2026, 9, 21, 9, 5, 0); // 2026-10-21 09:05 local (Wednesday)
    const en = expandTemplateBody("## {{date}} {{time}} ({{weekday}})", fixed, "en");
    expect(en).toBe("## 2026-10-21 09:05 (Wednesday)");
    const ru = expandTemplateBody("## {{date}} {{time}} ({{weekday}})", fixed, "ru");
    expect(ru).toMatch(/^## 2026-10-21 09:05 \(среда\)$/i);
  });

  it("replaces active /query token cleanly and places caret at end", () => {
    const edit = applyTemplateSuggestion("План: /утр далее", 6, 10, "## Утро\n- ");
    expect(edit.value).toBe("План: ## Утро\n-  далее");
    expect(edit.start).toBe(16);
    expect(edit.end).toBe(16);
  });
});
