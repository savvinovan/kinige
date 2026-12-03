import { memo, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type MouseEvent } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "../controls/Button";
import { positionBelow, type MenuPosition } from "../menu/ContextMenu";
import { renderMarkdown } from "./markdown";
import { LinkPreviewCard } from "./LinkPreviewCard";
import { MessageActions } from "./MessageActions";
import { MessageCaption } from "./MessageCaption";
import { MessageEditor } from "./MessageEditor";
import { MessageMenu } from "./MessageMenu";
import { MessageMeta } from "./MessageMeta";
import { messageClasses } from "./messageClasses";
import type { MessageProps } from "./MessageProps";
import { selectedTextIn, useCopy } from "./useCopy";
import { useActionsPlacement } from "./useActionsPlacement";
import { useEditWidth } from "./useEditWidth";
import type { ReactionView } from "../../api/generated/ReactionView";
import { useMessageReactions } from "../reactions/useMessageReactions";
import "./message.css";
import "./message-bleed.css";
import "./message-sticker.css";
import "./markdown.css";

const NO_REACTIONS: readonly ReactionView[] = [];

export type { MessageProps } from "./MessageProps";

/**
 * A message is a bubble without a tail and avatar; the time is small in the bottom right corner on the same line as the end of the text.
 * The gap to neighboring bubbles is set by the feed (a series - smaller), here is only the bubble itself.
 *
 * Slice 3: the action row and the context menu (right click, "more", Shift+F10 or the menu key on any element of the bubble),
 * editing in the bubble, the task checkbox, the "favorite" mark, the deleted bubble, clickable tags and `- [ ]` boxes.
 * The component is "dumb": state (mode, flags) and handlers come from outside.
 */
export const Message = memo(function Message({
  markdown,
  sentAt,
  timeZone,
  status = "sent",
  highlighted = false,
  onRetry,
  onOpenLink,
  showActions = false,
  isTask = false,
  taskDone = false,
  favorite = false,
  pinned = false,
  byAgent = false,
  readOnly = false,
  quote,
  attachments,
  timeBeside = false,
  imagesOnly = false,
  sticker = false,
  caption,
  onAttachmentDetails,
  onVersions,
  reactions = NO_REACTIONS,
  reactionKeysHad,
  reactionCounts,
  onReact,
  tags,
  markTerms,
  mode = "view",
  onEdit,
  onSaveEdit,
  onCancelEdit,
  editError,
  onToggleTask,
  onToggleDone,
  onToggleFavorite,
  onTogglePin,
  onChangeDate,
  onReply,
  onSelect,
  onHistory,
  selectionMode = false,
  onDelete,
  onRestore,
  onToggleTaskItem,
  onTagClick,
  moveTargets,
  onMoveTo,
  onDragStart,
}: MessageProps) {
  const { t } = useTranslation();
  const failed = status === "failed";
  const viewing = mode === "view" && !selectionMode;
  const labelDone = t("message.taskDone");
  const labelTodo = t("message.taskTodo");
  const labelItem = t("message.taskItem");
  const interactiveTasks = viewing && !readOnly && onToggleTaskItem !== undefined;
  // Reactions: chips under the text, and the time moves to the right end of their row. The text keeps its spacer for the time, so the bubble does not
  // get narrower and the hover bar, which stands at its right edge, does not move sideways when the first reaction is put.
  const reacted = reactions.length > 0 && mode !== "editing";
  const tagsKey = (tags ?? []).join(" ");
  // Search words are separated by a space: a word is a run of letters and digits, with no space in it.
  const markKey = (markTerms ?? []).join(" ");
  const html = useMemo(
    () =>
      renderMarkdown(markdown, {
        timeSpacer: !failed,
        taskLabels: { done: labelDone, todo: labelTodo, item: labelItem },
        tags: tagsKey === "" ? undefined : tagsKey.split(" "),
        interactiveTasks,
        marks: markKey === "" ? undefined : markKey.split(" "),
      }),
    [markdown, failed, labelDone, labelTodo, labelItem, tagsKey, interactiveTasks, markKey],
  );
  // The message ends with a block (code): the last line has no spacer, the time sits under the block.
  const captioned = caption !== undefined && markdown.trim() === "" && mode === "view";
  const timeBelow = !failed && !reacted && !html.includes("message__spacer") && !(timeBeside && mode !== "editing") && !captioned;

  const plate = useRef<HTMLElement>(null);
  const { state: copyState, copy } = useCopy();
  const [menu, setMenu] = useState<{ position: MenuPosition; selection: string | null } | null>(null);

  // Action row: to the right of the bubble; in a narrow window, slightly above the bubble at its right edge; at the top edge of the feed, inside.
  // Visible while the mouse is in the feed row (and a short delay after it leaves). Details are in useActionsPlacement.
  const { wrap, inside, flip, shown } = useActionsPlacement(`${html}|${mode}|${reactions.length}`);
  // A deleted entry keeps its chips as labels: nothing in the trash is changed.
  const reaction = useMessageReactions({ reactions, keysHad: reactionKeysHad, counts: reactionCounts, onReact, readOnly: readOnly || mode === "deleted", barShown: shown || showActions || menu !== null, wrap, plate });

  useEditWidth(plate, mode, html);

  // Editing is over (Enter or Esc): the field disappears, and focus must stay on the entry, otherwise the keyboard loses its place
  // (found in a live check). The bubble is not in the Tab order (tabIndex -1) but takes focus programmatically; Shift+F10 on it
  // opens the menu, Tab goes to its buttons and tags.
  const wasEditing = useRef(false);
  useLayoutEffect(() => {
    if (wasEditing.current && mode !== "editing") plate.current?.focus();
    wasEditing.current = mode === "editing";
  }, [mode]);

  const openMenu = (position: MenuPosition) => {
    if (viewing) setMenu({ position, selection: selectedTextIn(plate.current) });
  };
  const copyNow = (selection: string | null) => void copy(selection ?? markdown);

  // The webview does not follow the link: a mouse click, Enter on a link from the keyboard (the browser turns it into a click) and the middle
  // button (auxclick) are cancelled; the system browser opens the address via `open_external_url` (the scheme is checked in Rust).
  const handleLinkClick = (event: MouseEvent<HTMLDivElement>) => {
    if (!(event.target instanceof Element)) return;
    const link = event.target.closest("a");
    if (!link) return;
    event.preventDefault();
    const href = link.getAttribute("href");
    // We do not open on the middle button: its click is "cancelled" as a navigation, and opening happens only on the primary one (click).
    if (event.type === "click" && href) onOpenLink?.(href);
  };

  // A `- [ ]` box in the text and a tag: activated by mouse, Enter and Space (they are spans with a role, not real buttons).
  const activate = (target: Element, root: HTMLElement): boolean => {
    const box = target.closest(".task__box");
    if (box && interactiveTasks) {
      const index = [...root.querySelectorAll(".task__box")].indexOf(box);
      onToggleTaskItem?.(index, box.getAttribute("aria-checked") !== "true");
      return true;
    }
    const tag = target.closest(".tag");
    if (tag && onTagClick) {
      onTagClick((tag.textContent ?? "").replace(/^#/, "").toLowerCase());
      return true;
    }
    return false;
  };
  const handleBodyClick = (event: MouseEvent<HTMLDivElement>) => {
    handleLinkClick(event);
    if (event.target instanceof Element) activate(event.target, event.currentTarget);
  };
  const handleBodyKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key !== " " && event.key !== "Enter") return;
    if (event.target instanceof Element && activate(event.target, event.currentTarget)) event.preventDefault();
  };

  // Menu from the keyboard: Shift+F10 or the menu key on any element of the bubble (row button, checkbox, link) opens it below that element.
  const handleKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (!viewing || !(event.target instanceof Element)) return;
    if (event.key === "ContextMenu" || (event.shiftKey && event.key === "F10")) {
      event.preventDefault();
      openMenu(positionBelow(event.target));
    }
  };

  const toggle = (handler: ((on: boolean) => void) | undefined, current: boolean) =>
    handler ? () => handler(!current) : undefined;
  const checkLocked = !viewing || readOnly || !onToggleDone;

  // The look of the bubble: the plain one, KINIG-132's picture bubble that the album fills edge to edge, or a sticker's frameless one (messageClasses.ts).
  const textless = markdown.trim() === "";
  const { className, stickerFrame } = messageClasses({ hasAttachments: Boolean(attachments), imagesOnly, sticker, mode, failed, isTask, taskDone, textless, captioned, reacted, hasQuote: Boolean(quote), highlighted, timeBelow, favorite, byAgent });
  const meta = <MessageMeta sentAt={sentAt} timeZone={timeZone} mode={mode} favorite={favorite} pinned={pinned} byAgent={byAgent} onRestore={onRestore} />;

  return (
    <>
      <div
        className={[
          "message-wrap",
          showActions || shown || menu || reaction.picking ? "message-wrap--actions" : "",
          inside ? "message-wrap--actions-inside" : "",
          inside && flip ? "message-wrap--actions-flip" : "",
        ]
          .filter(Boolean)
          .join(" ")}
        ref={wrap}
        onContextMenu={(event) => {
          if (!viewing) return;
          event.preventDefault();
          openMenu({ x: event.clientX, y: event.clientY });
        }}
        onKeyDown={handleKeyDown}
      >
        <article
          className={className}
          ref={plate}
          tabIndex={-1}
          onPointerDown={
            onDragStart && viewing && !readOnly && !failed
              ? (event) => {
                  if (plate.current) onDragStart(event, plate.current);
                }
              : undefined
          }
        >
          {isTask ? (
            <button
              type="button"
              role="checkbox"
              className="message__check"
              aria-checked={taskDone}
              aria-disabled={checkLocked || undefined}
              aria-label={t("message.taskCheck")}
              onClick={() => {
                if (!checkLocked) onToggleDone?.(!taskDone);
              }}
            />
          ) : null}
          <div className="message__content">
            {mode === "view" ? quote : null}
            {/* A sticker: the time pill sits on its picture, so the picture and the time share a box (the chips and the quote stay outside it). */}
            {mode === "editing" ? null : stickerFrame ? <div className="message__sticker">{attachments}{meta}</div> : attachments}
            {mode === "editing" ? (
              <MessageEditor initial={markdown} onSave={(text) => onSaveEdit?.(text)} onCancel={() => onCancelEdit?.()} />
            ) : captioned && caption ? (
              <MessageCaption caption={caption} />
            ) : markdown.trim() === "" && attachments ? null : (
              <div
                className="markdown"
                onClick={handleBodyClick}
                onAuxClick={handleLinkClick}
                onKeyDown={handleBodyKeyDown}
                dangerouslySetInnerHTML={{ __html: html }}
              />
            )}
            {mode === "view" ? <LinkPreviewCard markdown={markdown} onOpenLink={onOpenLink} /> : null}
            {mode === "editing" && editError ? (
              <p className="message__error" role="alert">
                {editError}
              </p>
            ) : null}
            {mode !== "editing" ? reaction.row : null}
            {viewing && onVersions ? (
              <Button className="message__versions" onClick={onVersions}>{t("sync.conflicts.open")}</Button>
            ) : null}
            {failed ? (
              <p className="message__error">
                {t("message.notSent")}{" "}
                <Button variant="inline" onClick={onRetry} aria-label={t("message.retryLabel")}>
                  {t("message.retry")}
                </Button>
              </p>
            ) : null}
          </div>
          {stickerFrame ? null : meta}
        </article>
        {viewing ? (
          <MessageActions
            copyState={copyState}
            onCopy={() => copyNow(selectedTextIn(plate.current))}
            isTask={isTask}
            favorite={favorite}
            readOnly={readOnly}
            onEdit={sticker ? undefined : onEdit}
            noEdit={sticker}
            noCopy={sticker}
            onToggleTask={toggle(onToggleTask, isTask)}
            onToggleFavorite={toggle(onToggleFavorite, favorite)}
            onReply={onReply}
            onMore={openMenu}
            menuOpen={menu !== null}
            reactions={reaction.bar}
          />
        ) : null}
      </div>
      {reaction.panel}
      {/* The menu is a sibling node, not a child of the wrapper: events from it (right click, keys) do not bubble into the bubble. */}
      {menu && viewing ? (
        <MessageMenu
          position={menu.position}
          isTask={isTask}
          favorite={favorite}
          pinned={pinned}
          readOnly={readOnly}
          onEdit={sticker ? undefined : onEdit}
          noEdit={sticker}
          noCopy={sticker}
          onToggleTask={toggle(onToggleTask, isTask)}
          onToggleFavorite={toggle(onToggleFavorite, favorite)}
          onTogglePin={toggle(onTogglePin, pinned)}
          onChangeDate={onChangeDate}
          onReply={onReply}
          onSelect={onSelect}
          onHistory={onHistory}
          onDelete={onDelete}
          onAttachmentDetails={onAttachmentDetails}
          onAddReaction={reaction.openFromMenu && menu ? () => reaction.openFromMenu?.(menu.position) : undefined}
          addReactionReason={reaction.menuReason}
          moveTargets={moveTargets}
          onMoveTo={onMoveTo}
          onCopy={() => copyNow(menu.selection)}
          onClose={() => setMenu(null)}
        />
      ) : null}
    </>
  );
});
