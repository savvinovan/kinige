import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { INBOX_ID } from "../../api/KinigeApi";
import { MockApi } from "../../api/MockApi";
import { I18n } from "../../i18n/I18n";
import { MainWindow } from "./MainWindow";

async function renderWindow(api: MockApi) {
  const settings = await api.getSettings();
  return render(
    <I18n language="en">
      <MainWindow api={api} initialSettings={settings} />
    </I18n>,
  );
}

describe("Slice 16: Export/Import, Shared Media, Tag Explorer & Opt-in Link Previews", () => {
  it("opens ExportDialog from ProfileMenu, exports, inspects, and imports in merge mode", async () => {
    const api = new MockApi();
    await api.sendMessage(INBOX_ID, "Portable journal entry #backup");
    await renderWindow(api);
    const user = userEvent.setup();

    await user.click(await screen.findByRole("button", { name: /Profile: Me/i }));
    await user.click(screen.getByRole("menuitem", { name: /^Export$/i }));

    expect(screen.getByRole("dialog", { name: /Export and import/i })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: /Choose folder and export/i }));
    expect(await screen.findByText(/Export saved to/i)).toBeInTheDocument();

    await user.click(screen.getByRole("tab", { name: /^Import$/i }));
    await user.click(screen.getByRole("button", { name: /Choose export folder/i }));
    expect(await screen.findByText(/Verified export from/i)).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: /^Import$/i }));
    expect(await screen.findByText(/Import complete/i)).toBeInTheDocument();
  });

  it("opens Shared Media drawer, switches to Links tab, and displays extracted URLs", async () => {
    const api = new MockApi();
    await api.sendMessage(INBOX_ID, "Read https://example.com/spec for details");
    await renderWindow(api);
    const user = userEvent.setup();

    const toggle = await screen.findByRole("button", { name: /Shared media and links/i });
    await user.click(toggle);

    const drawer = await screen.findByRole("complementary", { name: /Media and links/i });
    const linksTab = await within(drawer).findByRole("tab", { name: /Links/i });
    await user.click(linksTab);
    expect(await within(drawer).findByText("https://example.com/spec")).toBeInTheDocument();
  });

  it("opens Tag Explorer, filters tags, and renames/merges a tag across entries", async () => {
    const api = new MockApi();
    await api.sendMessage(INBOX_ID, "First note #draft");
    await api.sendMessage(INBOX_ID, "Second note #draft and #final");
    await renderWindow(api);
    const user = userEvent.setup();

    await user.click(await screen.findByRole("button", { name: /Tags/i }));
    expect(await screen.findByText("draft")).toBeInTheDocument();

    const renameButtons = screen.getAllByRole("button", { name: /Rename or merge tag/i });
    await user.click(renameButtons[0]!);

    const input = screen.getByPlaceholderText(/New tag name/i);
    await user.clear(input);
    await user.type(input, "final");
    expect(screen.getByText(/Merges #draft into existing #final/i)).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: /^Merge$/i }));
    expect(await screen.findByText(/Updated 2 entries/i)).toBeInTheDocument();
    await waitFor(() => {
      expect(screen.queryByText("draft")).not.toBeInTheDocument();
    });
  });

  it("keeps link previews off by default and renders text-only preview card only when enabled", async () => {
    const api = new MockApi();
    api.feedExtras.slice16.mockPreviews.set("https://example.com/article", {
      url: "https://example.com/article",
      title: "Example Article Title",
      description: "Clean text-only OpenGraph summary",
      siteName: "Example",
    });
    await api.sendMessage(INBOX_ID, "Check https://example.com/article");

    // Disabled by default: card is NOT rendered
    const first = await renderWindow(api);
    await screen.findByText(/Check/i);
    expect(screen.queryByText("Example Article Title")).not.toBeInTheDocument();
    first.unmount();

    // Enabled in Settings: card renders cleanly
    await api.setLinkPreviews(true);
    await renderWindow(api);
    expect(await screen.findByText("Example Article Title")).toBeInTheDocument();
    expect(screen.getByText("Clean text-only OpenGraph summary")).toBeInTheDocument();
  });
});
