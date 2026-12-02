import { useTranslation } from "react-i18next";
import { IconButton } from "../controls/IconButton";
import { ForestToggle } from "../forest/ForestToggle";

interface ChatTopBarProps {
  /** The open chat's name as the sidebar shows it (`displayName`: Inbox is translated); empty when the chat is not in the list. */
  title: string;
  /** The forest switch at the right end; without it the bar carries the name alone. */
  forestMenu?: { hidden: boolean; onToggle: () => void };
  /** Slice 16: optional Shared Media / Files / Links / Voice drawer toggle button. */
  sharedMedia?: { open: boolean; onToggle: () => void };
}

/**
 * The thin bar at the top of the feed column (KINIG-134, KINIG-150): the open chat's name at the left end, one line cut with
 * an ellipsis, and the shared-media + forest switches at the right end.
 */
export function ChatTopBar({ title, forestMenu, sharedMedia }: ChatTopBarProps) {
  const { t } = useTranslation();
  return (
    <div className="main-window__topbar">
      {title === "" ? (
        <div className="main-window__title" />
      ) : (
        <h1 className="main-window__title" title={title}>
          {title}
        </h1>
      )}
      {sharedMedia ? (
        <IconButton
          icon="media"
          label={t("sharedMedia.button")}
          aria-pressed={sharedMedia.open}
          onClick={sharedMedia.onToggle}
        />
      ) : null}
      {forestMenu ? <ForestToggle hidden={forestMenu.hidden} onToggle={forestMenu.onToggle} /> : null}
    </div>
  );
}
