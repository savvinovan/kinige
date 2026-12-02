import { useTranslation } from "react-i18next";
import type { AttachmentView } from "../../api/generated/AttachmentView";
import type { SharedMediaItem } from "../../api/generated/SharedMediaItem";
import type { SharedMediaKind } from "../../api/generated/SharedMediaKind";
import type { SharedMediaPage } from "../../api/generated/SharedMediaPage";
import { useLanguage } from "../../i18n/I18n";
import { useMediaUrl } from "../attachments/mediaUrl";
import { IconButton } from "../controls/IconButton";
import { longDay } from "../forest/forestText";
import { Icon } from "../icons/Icon";
import { ChatTile } from "../sidebar/ChatTile";
import "./shared-media.css";

export interface SharedMediaDrawerProps {
  kind: SharedMediaKind;
  scope: "chat" | "all";
  canScopeChat: boolean;
  page: SharedMediaPage | null;
  loading: boolean;
  onChangeKind: (kind: SharedMediaKind) => void;
  onChangeScope: (scope: "chat" | "all") => void;
  onClose: () => void;
  onJump: (item: SharedMediaItem) => void;
  onOpenImage?: (attachment: AttachmentView) => void;
  onOpenLink?: (url: string) => void;
}

const TABS: readonly SharedMediaKind[] = ["media", "files", "links", "voice"];

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

function formatDuration(ms: number | null): string {
  if (ms === null || ms < 0) return "0:00";
  const secs = Math.round(ms / 1000);
  const mins = Math.floor(secs / 60);
  const rem = secs % 60;
  return `${mins}:${rem.toString().padStart(2, "0")}`;
}

/** Side drawer showing shared photos, files, links, and voice notes for the active chat or entire journal (slice 16). */
export function SharedMediaDrawer({
  kind,
  scope,
  canScopeChat,
  page,
  loading,
  onChangeKind,
  onChangeScope,
  onClose,
  onJump,
  onOpenImage,
  onOpenLink,
}: SharedMediaDrawerProps) {
  const { t } = useTranslation();
  const language = useLanguage();
  const getMediaUrl = useMediaUrl();
  const counts = page?.counts ?? { media: 0, files: 0, voice: 0, links: 0 };
  const items = page?.items ?? [];

  const tabLabel = (k: SharedMediaKind) =>
    k === "media"
      ? t("sharedMedia.tabMedia")
      : k === "files"
        ? t("sharedMedia.tabFiles")
        : k === "links"
          ? t("sharedMedia.tabLinks")
          : t("sharedMedia.tabVoice");

  const emptyLabel =
    kind === "media"
      ? t("sharedMedia.emptyMedia")
      : kind === "files"
        ? t("sharedMedia.emptyFiles")
        : kind === "links"
          ? t("sharedMedia.emptyLinks")
          : t("sharedMedia.emptyVoice");

  return (
    <aside className="shared-media" aria-label={t("sharedMedia.title")}>
      <header className="shared-media__header">
        <h2 className="shared-media__title">{t("sharedMedia.title")}</h2>
        <IconButton icon="close" label={t("common.close")} onClick={onClose} />
      </header>

      {canScopeChat ? (
        <div className="shared-media__scope" role="group" aria-label={t("sharedMedia.title")}>
          <button
            type="button"
            className={scope === "chat" ? "shared-media__pill shared-media__pill--active" : "shared-media__pill"}
            aria-pressed={scope === "chat"}
            onClick={() => onChangeScope("chat")}
          >
            {t("sharedMedia.scopeChat")}
          </button>
          <button
            type="button"
            className={scope === "all" ? "shared-media__pill shared-media__pill--active" : "shared-media__pill"}
            aria-pressed={scope === "all"}
            onClick={() => onChangeScope("all")}
          >
            {t("sharedMedia.scopeAll")}
          </button>
        </div>
      ) : null}

      <div className="shared-media__tabs" role="tablist">
        {TABS.map((k) => {
          const count = counts[k];
          return (
            <button
              key={k}
              type="button"
              role="tab"
              aria-selected={kind === k}
              className={kind === k ? "shared-media__tab shared-media__tab--active" : "shared-media__tab"}
              onClick={() => onChangeKind(k)}
            >
              <span>{tabLabel(k)}</span>
              {count > 0 ? <span className="shared-media__count">{count}</span> : null}
            </button>
          );
        })}
      </div>

      <div className="shared-media__body">
        {loading && items.length === 0 ? null : items.length === 0 ? (
          <p className="shared-media__empty">{emptyLabel}</p>
        ) : kind === "media" ? (
          <div className="shared-media__grid">
            {items.map((item) => {
              const att = item.attachment;
              if (!att) return null;
              return (
                <button
                  key={`${item.messageId}-${att.id}`}
                  type="button"
                  className="shared-media__thumb"
                  aria-label={att.spoiler ? t("sharedMedia.spoilerLabel") : att.name}
                  onClick={() => {
                    if (onOpenImage && !att.spoiler) onOpenImage(att);
                    else onJump(item);
                  }}
                >
                  {att.spoiler ? (
                    <span className="shared-media__spoiler">
                      <Icon name="eyeOff" />
                    </span>
                  ) : att.state === "local" ? (
                    <img
                      src={getMediaUrl("thumb", att.id)}
                      alt={att.name}
                      className="shared-media__img"
                      loading="lazy"
                    />
                  ) : (
                    <span className="shared-media__spoiler">
                      <Icon name="media" />
                    </span>
                  )}
                </button>
              );
            })}
          </div>
        ) : (
          <ul className="shared-media__list">
            {items.map((item, idx) => (
              <li key={`${item.messageId}-${item.attachment?.id ?? item.url ?? idx}`} className="shared-media__row">
                <button type="button" className="shared-media__row-btn" onClick={() => onJump(item)}>
                  <span className="shared-media__row-icon">
                    <Icon name={kind === "links" ? "link" : kind === "voice" ? "voice" : "file"} />
                  </span>
                  <span className="shared-media__row-main">
                    <span className="shared-media__row-title">
                      {kind === "links"
                        ? item.url
                        : kind === "voice"
                          ? `${t("voice.note")} · ${formatDuration(item.attachment?.durationMs ?? null)}`
                          : item.attachment?.name}
                    </span>
                    <span className="shared-media__row-meta">
                      {scope === "all" ? (
                        <span className="shared-media__chat">
                          <ChatTile
                            chat={{ emoji: item.chatIcon ?? "", tint: item.chatColor }}
                            name={item.chatIsInbox ? t("chat.inbox") : item.chatTitle}
                            size="small"
                          />
                          <span>{item.chatIsInbox ? t("chat.inbox") : item.chatTitle}</span>
                        </span>
                      ) : null}
                      {kind === "files" && item.attachment ? (
                        <span>{formatBytes(item.attachment.byteSize)}</span>
                      ) : null}
                      <span>{longDay(item.journalDate, language)}</span>
                    </span>
                    {kind === "links" && item.snippet ? (
                      <span className="shared-media__snippet">{item.snippet}</span>
                    ) : null}
                  </span>
                </button>
                {kind === "links" && item.url && onOpenLink ? (
                  <IconButton
                    icon="externalLink"
                    label={item.url}
                    onClick={() => onOpenLink(item.url ?? "")}
                  />
                ) : null}
              </li>
            ))}
          </ul>
        )}
      </div>
    </aside>
  );
}
