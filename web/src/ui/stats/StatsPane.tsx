import { useTranslation } from "react-i18next";
import type { JournalStats } from "../../api/generated/JournalStats";
import { IconButton } from "../controls/IconButton";
import { Icon } from "../icons/Icon";
import "./stats-pane.css";

export interface StatsPaneProps {
  stats: JournalStats | null;
  loading: boolean;
  onOpenChat: (chatId: string) => void;
  onSelectTag: (tag: string) => void;
  onClose: () => void;
}

function barHeightPct(value: number, max: number): string {
  if (value <= 0 || max <= 0) return "0%";
  const pct = Math.max(8, Math.round((value / max) * 100));
  return `${pct}%`;
}

const WEEKDAY_KEYS = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"] as const;

/** Local Journal Statistics & Streaks Dashboard (slice 18). */
export function StatsPane({ stats, loading, onOpenChat, onSelectTag, onClose }: StatsPaneProps) {
  const { t, i18n } = useTranslation();
  const fmt = (n: number) => new Intl.NumberFormat(i18n.language).format(n);
  const weekdays = WEEKDAY_KEYS.map((key) => t(`stats.weekday.${key}`));

  const max30 = stats ? Math.max(1, ...stats.last30Days.map((d) => d.entries)) : 1;
  const maxWeekday = stats ? Math.max(1, ...stats.byWeekday) : 1;
  const maxHour = stats ? Math.max(1, ...stats.byHour) : 1;

  return (
    <section className="stats-pane" aria-label={t("stats.title")}>
      <header className="stats-pane__header">
        <span className="stats-pane__header-icon" aria-hidden="true">
          <Icon name="barChart" />
        </span>
        <h1 className="stats-pane__title">{t("stats.title")}</h1>
        <IconButton icon="close" label={t("common.close")} onClick={onClose} />
      </header>

      <div className="stats-pane__body">
        {loading && stats === null ? null : !stats || stats.totalEntries === 0 ? (
          <p className="stats-pane__empty">{t("stats.empty")}</p>
        ) : (
          <div className="stats-pane__content">
            <div className="stats-pane__kpis">
              <article className="stats-card stats-card--accent">
                <div className="stats-card__label">
                  <Icon name="flame" />
                  <span>{t("stats.currentStreak")}</span>
                </div>
                <div className="stats-card__value">{t("stats.daysCount", { count: stats.currentStreak })}</div>
                <div className="stats-card__sub">
                  {t("stats.longestStreak")}: {t("stats.daysCount", { count: stats.longestStreak })}
                </div>
              </article>

              <article className="stats-card">
                <div className="stats-card__label">{t("stats.totalEntries")}</div>
                <div className="stats-card__value">{fmt(stats.totalEntries)}</div>
                <div className="stats-card__sub">
                  {t("stats.last7Days")}: {fmt(stats.entriesLast7Days)} · {t("stats.last30Days")}: {fmt(stats.entriesLast30Days)}
                </div>
              </article>

              <article className="stats-card">
                <div className="stats-card__label">{t("stats.totalWords")}</div>
                <div className="stats-card__value">{fmt(stats.totalWords)}</div>
                <div className="stats-card__sub">
                  {t("stats.activeDays")}: {fmt(stats.activeDays)}
                </div>
              </article>

              <article className="stats-card">
                <div className="stats-card__label">{t("stats.tasksSummary")}</div>
                <div className="stats-card__value">{fmt(stats.openTasks + stats.completedTasks)}</div>
                <div className="stats-card__sub">
                  {t("stats.tasksDetail", { done: fmt(stats.completedTasks), open: fmt(stats.openTasks) })}
                </div>
              </article>
            </div>

            <section className="stats-panel" aria-label={t("stats.activity30Days")}>
              <h2 className="stats-panel__title">{t("stats.activity30Days")}</h2>
              <div className="stats-bars stats-bars--days">
                {stats.last30Days.map((day) => {
                  const label = t("stats.dayBarLabel", {
                    date: day.date,
                    entries: day.entries,
                    words: day.words,
                  });
                  return (
                    <div key={day.date} className="stats-bars__col" title={label} aria-label={label}>
                      <div className="stats-bars__track">
                        <div
                          className={day.entries > 0 ? "stats-bars__fill" : "stats-bars__fill stats-bars__fill--zero"}
                          style={{ height: barHeightPct(day.entries, max30) }}
                        />
                      </div>
                    </div>
                  );
                })}
              </div>
              <div className="stats-bars__axis">
                <span>{stats.last30Days[0]?.date ?? ""}</span>
                <span>{stats.last30Days[stats.last30Days.length - 1]?.date ?? stats.today}</span>
              </div>
            </section>

            <div className="stats-pane__grid">
              <section className="stats-panel" aria-label={t("stats.byWeekday")}>
                <h2 className="stats-panel__title">{t("stats.byWeekday")}</h2>
                <div className="stats-bars stats-bars--weekdays">
                  {stats.byWeekday.map((count, idx) => (
                    <div key={idx} className="stats-bars__col" title={`${weekdays[idx] ?? ""}: ${count}`}>
                      <div className="stats-bars__track">
                        <div
                          className={count > 0 ? "stats-bars__fill" : "stats-bars__fill stats-bars__fill--zero"}
                          style={{ height: barHeightPct(count, maxWeekday) }}
                        />
                      </div>
                      <span className="stats-bars__label">{weekdays[idx] ?? ""}</span>
                    </div>
                  ))}
                </div>
              </section>

              <section className="stats-panel" aria-label={t("stats.byHour")}>
                <h2 className="stats-panel__title">{t("stats.byHour")}</h2>
                <div className="stats-bars stats-bars--hours">
                  {stats.byHour.map((count, hr) => {
                    const hh = String(hr).padStart(2, "0");
                    const label = t("stats.hourBarLabel", { hour: hh, entries: count });
                    return (
                      <div key={hr} className="stats-bars__col" title={label} aria-label={label}>
                        <div className="stats-bars__track">
                          <div
                            className={count > 0 ? "stats-bars__fill" : "stats-bars__fill stats-bars__fill--zero"}
                            style={{ height: barHeightPct(count, maxHour) }}
                          />
                        </div>
                        {hr % 6 === 0 ? <span className="stats-bars__label">{hh}</span> : <span className="stats-bars__label" />}
                      </div>
                    );
                  })}
                </div>
              </section>
            </div>

            <div className="stats-pane__grid">
              {stats.topChats.length > 0 ? (
                <section className="stats-panel" aria-label={t("stats.topChats")}>
                  <h2 className="stats-panel__title">{t("stats.topChats")}</h2>
                  <ul className="stats-list">
                    {stats.topChats.map((chat) => (
                      <li key={chat.chatId}>
                        <button
                          type="button"
                          className="stats-list__btn"
                          onClick={() => onOpenChat(chat.chatId)}
                        >
                          <span className="stats-list__name">
                            {chat.isInbox ? t("chat.inbox") : chat.title}
                          </span>
                          <span className="stats-list__count">{fmt(chat.entries)}</span>
                        </button>
                      </li>
                    ))}
                  </ul>
                </section>
              ) : null}

              {stats.topTags.length > 0 ? (
                <section className="stats-panel" aria-label={t("stats.topTags")}>
                  <h2 className="stats-panel__title">{t("stats.topTags")}</h2>
                  <div className="stats-tags">
                    {stats.topTags.map((tag) => (
                      <button
                        key={tag.tag}
                        type="button"
                        className="stats-tag-chip"
                        onClick={() => onSelectTag(tag.tag)}
                      >
                        <span>#{tag.tag}</span>
                        <span className="stats-tag-chip__count">{fmt(tag.count)}</span>
                      </button>
                    ))}
                  </div>
                </section>
              ) : null}
            </div>
          </div>
        )}
      </div>
    </section>
  );
}
