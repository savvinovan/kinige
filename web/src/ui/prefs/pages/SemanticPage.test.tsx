import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen } from "../../../test/render";
import { NO_SEMANTIC_CONTROLS, SemanticPage, type SemanticControls } from "./SemanticPage";

const setup = (overrides: Partial<SemanticControls> = {}) => {
  const props: SemanticControls = {
    ...NO_SEMANTIC_CONTROLS,
    onToggle: vi.fn(),
    onModelChange: vi.fn(),
    onSaveKey: vi.fn(),
    onClearKey: vi.fn(),
    onRebuild: vi.fn(),
    onClearIndex: vi.fn(),
    ...overrides,
  };
  const view = render(<SemanticPage {...props} />);
  return { props, ...view };
};

describe("SemanticPage (slice 17)", () => {
  it("disables toggle and rebuild without a saved API key, and submits key while clearing input", () => {
    const { props } = setup();
    expect(screen.getByRole("checkbox", { name: "Включить умный поиск" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Обновить индекс" })).toBeDisabled();

    const field = screen.getByLabelText("API-ключ OpenRouter") as HTMLInputElement;
    expect(field.type).toBe("password");
    fireEvent.change(field, { target: { value: "  test-openrouter-placeholder-token  " } });
    fireEvent.click(screen.getByRole("button", { name: "Сохранить ключ" }));

    expect(props.onSaveKey).toHaveBeenCalledWith("test-openrouter-placeholder-token");
    expect(field.value).toBe("");
  });

  it("shows saved-key state without echoing key and wires toggle, model, rebuild, and clear actions", () => {
    const { props } = setup({
      status: {
        enabled: true,
        model: "bge_m3",
        hasKey: true,
        indexedCount: 42,
        totalEligible: 50,
        usingFileFallback: true,
      },
      lastReport: { indexed: 5, skipped: 37, removed: 1, totalIndexed: 42 },
    });

    expect(screen.getByText("API-ключ сохранён в системном хранилище секретов.")).toBeInTheDocument();
    expect(screen.getByText(/правами 0600/)).toBeInTheDocument();
    expect(screen.getByText(/Проиндексировано 42 из 50 доступных записей/)).toBeInTheDocument();
    expect(screen.getByText(/Проиндексировано новых записей: 5/)).toBeInTheDocument();

    fireEvent.click(screen.getByRole("checkbox", { name: "Включить умный поиск" }));
    expect(props.onToggle).toHaveBeenCalledWith(false);

    fireEvent.click(screen.getByLabelText(/Qwen3 Embedding 8B/i));
    expect(props.onModelChange).toHaveBeenCalledWith("qwen3_embedding8b");

    fireEvent.click(screen.getByRole("button", { name: "Обновить индекс" }));
    expect(props.onRebuild).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole("button", { name: "Очистить индекс" }));
    expect(props.onClearIndex).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole("button", { name: "Удалить ключ" }));
    expect(props.onClearKey).toHaveBeenCalledTimes(1);
  });
});
