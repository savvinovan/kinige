import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { I18n } from "../../i18n/I18n";
import { ErrorBoundary } from "./ErrorBoundary";

function Boom(): never {
  throw new Error("boom");
}

describe("ErrorBoundary", () => {
  it("renders a calm recovery view, reports the crash category once, and runs onReload", async () => {
    const consoleSpy = vi.spyOn(console, "error").mockImplementation(() => undefined);
    const onCrash = vi.fn();
    const onReload = vi.fn();
    try {
      render(
        <I18n language="en">
          <ErrorBoundary onCrash={onCrash} onReload={onReload}>
            <Boom />
          </ErrorBoundary>
        </I18n>,
      );
      expect(screen.getByRole("alert")).toBeInTheDocument();
      expect(screen.getByText("Something went wrong")).toBeInTheDocument();
      expect(onCrash).toHaveBeenCalledTimes(1);

      await userEvent.click(screen.getByRole("button", { name: "Reload" }));
      expect(onReload).toHaveBeenCalledTimes(1);
    } finally {
      consoleSpy.mockRestore();
    }
  });
});
