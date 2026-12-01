import { describe, expect, it, vi } from "vitest";
import { KinigeApiError } from "../../api/KinigeApi";
import { MockApi } from "../../api/MockApi";
import type { CredentialAction } from "../../api/generated/CredentialAction";
import type { CredentialOptions } from "../../api/generated/CredentialOptions";
import type { SyncView } from "../../api/generated/SyncView";
import { fireEvent, render, screen, waitFor, within } from "../../test/render";
import { SyncAccountDialog } from "./SyncAccountDialog";

const server = "https://example.test/";
const local: SyncView = { status: "local", server: null, login: null, fileCredentials: false };
const connected: SyncView = { status: "current", server, login: "fixture", fileCredentials: false };

function context(view = local) {
  const api = new MockApi();
  const options: CredentialOptions = { minPasswordChars: 8, pending: null };
  vi.spyOn(api.syncCredentials, "status").mockImplementation(async () => ({ ...options }));
  const act = vi.spyOn(api.syncCredentials, "act");
  const onStatus = vi.fn();
  return {
    act, options, onStatus,
    open: () => render(<SyncAccountDialog api={api} view={view} onStatus={onStatus} onClose={vi.fn()} />, { language: "en" }),
  };
}

function fill(dialog: HTMLElement, name: string, value: string) {
  fireEvent.change(within(dialog).getByLabelText(name), { target: { value } });
}

describe("desktop credentials", () => {
  it("preserves Unicode and spaces and separates a successful PDF save from sending registration", async () => {
    const flow = context();
    let cancelSave = true;
    flow.act.mockImplementation(async (action: CredentialAction) => {
      switch (action.kind) {
        case "prepareRegistration":
          flow.options.pending = { stage: "registerUnsaved", server, login: "fixture" };
          return { kind: "prepared", phrase: Array.from({ length: 24 }, () => "fixture").join(" ") };
        case "saveKit":
          if (cancelSave) {
            cancelSave = false;
            return { kind: "kitSave", saved: false };
          }
          flow.options.pending = { stage: "registerSaved", server, login: "fixture" };
          return { kind: "kitSave", saved: true };
        case "confirmKit":
          return { kind: "finished", view: connected };
        default:
          throw new Error("unexpected credential action");
      }
    });
    flow.open();
    fireEvent.click(await screen.findByRole("button", { name: "Create an account" }));
    const dialog = screen.getByRole("dialog", { name: "Create an account" });
    expect(within(dialog).getByLabelText("New password")).toHaveAccessibleDescription(/at least 8 characters/);
    fill(dialog, "Kinige server address", server);
    fill(dialog, "Login", "fixture");
    const password = "  ж🪴中áå ";
    fill(dialog, "New password", password);
    fireEvent.click(within(dialog).getByRole("button", { name: "Prepare recovery words" }));
    expect(await within(dialog).findAllByRole("listitem")).toHaveLength(24);
    expect(flow.act).toHaveBeenNthCalledWith(1, { kind: "prepareRegistration", server, login: "fixture", password });

    fireEvent.click(within(dialog).getByRole("button", { name: "Save PDF…" }));
    await waitFor(() => expect(within(dialog).getByRole("button", { name: "Save PDF…" })).toBeEnabled());
    expect(within(dialog).queryByRole("button", { name: "Saved" })).not.toBeInTheDocument();
    fireEvent.click(within(dialog).getByRole("button", { name: "Save PDF…" }));
    const confirm = await within(dialog).findByRole("button", { name: "Saved" });
    expect(within(dialog).queryByRole("listitem")).not.toBeInTheDocument();
    expect(flow.act).toHaveBeenCalledTimes(3);
    fireEvent.click(confirm);
    expect(await within(dialog).findByText("Your account is ready. Sync is starting.")).toBeInTheDocument();
    expect(flow.act).toHaveBeenNthCalledWith(4, { kind: "confirmKit", oldWords: null });
    expect(flow.onStatus).toHaveBeenCalledWith(connected);
  });

  it("resumes saved registration and keeps the PDF when the login is taken", async () => {
    const flow = context();
    flow.options.pending = { stage: "registerSaved", server, login: "fixture" };
    flow.act.mockImplementation(async (action) => {
      if (action.kind === "confirmKit") {
        flow.options.pending = { stage: "registerLoginTaken", server, login: "fixture" };
        throw new KinigeApiError("sync_registration_login_taken");
      }
      flow.options.pending = { stage: "registerSaved", server, login: "replacement" };
      return { kind: "updated" };
    });
    flow.open();
    fireEvent.click(await screen.findByRole("button", { name: "Continue account creation" }));
    const dialog = screen.getByRole("dialog", { name: "Create an account" });
    expect(within(dialog).queryByLabelText(/password/i)).not.toBeInTheDocument();
    fireEvent.click(within(dialog).getByRole("button", { name: "Saved" }));
    expect(await within(dialog).findByText(/keep the PDF/)).toBeInTheDocument();
    fill(dialog, "Login", "replacement");
    fireEvent.click(within(dialog).getByRole("button", { name: "Continue" }));
    expect(await within(dialog).findByRole("button", { name: "Saved" })).toBeInTheDocument();
    expect(flow.act.mock.calls.map(([action]) => action.kind)).toEqual(["confirmKit", "renameRegistration"]);
  });

  it("settles interrupted recovery after restart even with a password below the current minimum", async () => {
    const flow = context();
    flow.options.pending = { stage: "recoverSent", server, login: "fixture" };
    flow.act.mockResolvedValue({ kind: "finished", view: connected });
    flow.open();
    fireEvent.click(await screen.findByRole("button", { name: "Continue account recovery" }));
    const dialog = screen.getByRole("dialog", { name: "Recover an account" });
    expect(within(dialog).queryByLabelText("Previous 24 recovery words")).not.toBeInTheDocument();
    fill(dialog, "Password", "old");
    fireEvent.click(within(dialog).getByRole("button", { name: "Check the new password" }));
    expect(await within(dialog).findByText("Your account is recovered. Sync is starting.")).toBeInTheDocument();
    expect(flow.act).toHaveBeenCalledWith({ kind: "settleRecovery", password: "old" });
  });

  it("recovers the old proof for a saved but unsent kit after restart", async () => {
    const flow = context();
    flow.options.pending = { stage: "recoverSaved", server, login: "fixture" };
    flow.act
      .mockRejectedValueOnce(new KinigeApiError("sync_recovery_words_required"))
      .mockResolvedValueOnce({ kind: "finished", view: connected });
    flow.open();
    fireEvent.click(await screen.findByRole("button", { name: "Continue account recovery" }));
    const dialog = screen.getByRole("dialog", { name: "Recover an account" });
    fireEvent.click(within(dialog).getByRole("button", { name: "Saved" }));
    await within(dialog).findByLabelText("Previous 24 recovery words");
    fill(dialog, "Previous 24 recovery words", "synthetic old recovery words");
    fireEvent.click(within(dialog).getByRole("button", { name: "Saved" }));
    expect(await within(dialog).findByText("Your account is recovered. Sync is starting.")).toBeInTheDocument();
    expect(flow.act).toHaveBeenLastCalledWith({ kind: "confirmKit", oldWords: "synthetic old recovery words" });
  });

  it("changes a password with an explicit revocation option and can check the previous password after losing a reply", async () => {
    const flow = context(connected);
    flow.act.mockImplementation(async (action) => {
      if (action.kind === "changePassword") {
        flow.options.pending = { stage: "changePassword", server, login: null };
        throw new KinigeApiError("sync_offline");
      }
      return { kind: "finished", view: connected };
    });
    flow.open();
    fireEvent.click(await screen.findByRole("button", { name: "Change password" }));
    const dialog = screen.getByRole("dialog", { name: "Change password" });
    fill(dialog, "Current password", "old");
    fill(dialog, "New password", "synthetic password");
    fireEvent.click(within(dialog).getByRole("checkbox", { name: "Sign out on other devices" }));
    fireEvent.click(within(dialog).getByRole("button", { name: "Change password" }));
    expect(await within(dialog).findByRole("button", { name: "Check the previous password" })).toBeEnabled();
    expect(flow.act).toHaveBeenNthCalledWith(1, {
      kind: "changePassword", currentPassword: "old", newPassword: "synthetic password", revokeOthers: true,
    });
    fill(dialog, "Password", "old");
    fireEvent.click(within(dialog).getByRole("button", { name: "Check the previous password" }));
    expect(await within(dialog).findByText("Your previous password is still active.")).toBeInTheDocument();
    expect(flow.act).toHaveBeenNthCalledWith(2, { kind: "settlePasswordChange", password: "old", previous: true });
  });

  it("allows discarding a saved-but-unsent recovery or rejected registration, while preserving the guard on sent recovery", async () => {
    const unsent = context();
    unsent.options.pending = { stage: "recoverSaved", server, login: "fixture" };
    unsent.act.mockImplementation(async () => {
      unsent.options.pending = null;
      return { kind: "updated" };
    });
    const rendered = unsent.open();
    fireEvent.click(await screen.findByRole("button", { name: "Continue account recovery" }));
    const dialog = screen.getByRole("dialog", { name: "Recover an account" });
    fireEvent.click(within(dialog).getByRole("button", { name: "Discard prepared kit" }));
    await waitFor(() => expect(unsent.act).toHaveBeenCalledWith({ kind: "discardPendingKit" }));
    rendered.unmount();

    const sent = context();
    sent.options.pending = { stage: "recoverSent", server, login: "fixture" };
    const sentRendered = sent.open();
    fireEvent.click(await screen.findByRole("button", { name: "Continue account recovery" }));
    const sentDialog = screen.getByRole("dialog", { name: "Recover an account" });
    expect(within(sentDialog).queryByRole("button", { name: "Discard prepared kit" })).not.toBeInTheDocument();
    sentRendered.unmount();

    const loginTaken = context();
    loginTaken.options.pending = { stage: "registerLoginTaken", server, login: "fixture" };
    loginTaken.act.mockResolvedValue({ kind: "updated" });
    const regRendered = loginTaken.open();
    fireEvent.click(await screen.findByRole("button", { name: "Continue account creation" }));
    const regDialog = screen.getByRole("dialog", { name: "Create an account" });
    fireEvent.click(within(regDialog).getByRole("button", { name: "Discard prepared kit" }));
    await waitFor(() => expect(loginTaken.act).toHaveBeenCalledWith({ kind: "discardPendingKit" }));
    regRendered.unmount();
  });

  it("keeps Sign in reachable when loginRequired coincides with a pending password change, and shows Sync now when blocked", async () => {
    const flow = context({ status: "loginRequired", server, login: "fixture", fileCredentials: false });
    flow.options.pending = { stage: "changePassword", server, login: null };
    const rendered = flow.open();
    expect(await screen.findByRole("button", { name: "Sign in" })).toBeInTheDocument();
    rendered.unmount();

    const blocked = context({ status: "blocked", server, login: "fixture", fileCredentials: false });
    blocked.open();
    expect(await screen.findByRole("button", { name: "Sync now" })).toBeInTheDocument();
  });
});
