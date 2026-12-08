import { Spinner } from '@gears-frontx/ui-kit';
import { Calendar, Check, Clock, Sparkles } from 'lucide-react';
import type { LucideIcon } from 'lucide-react';
import type { ReactNode } from 'react';
import type { Category, Recommendation } from '../recommendations-protocol';
import { t } from '../translation';
import styles from './app.module.css';
import { useRecommendations } from './useRecommendations';
import type { RecommendationsState } from './useRecommendations';
import { WidgetCard } from './WidgetCard';

/** The saving of one card: a range of minutes, or one number when the ends are the same. */
export function savingRange({ low, high }: Pick<Recommendation, 'low' | 'high'>): string {
  return low === high ? String(high) : `${low}–${high}`;
}

const categoryIcons: Readonly<Record<Category, LucideIcon>> = {
  Automate: Calendar,
  Consolidate: Check,
  Focus: Clock,
};

/** The colours of the cards, in turn: the design's category colours, not tied to a category. */
const tones = ['blue', 'teal', 'purple'] as const;

function RecommendationTile({
  recommendation,
  index,
}: {
  readonly recommendation: Recommendation;
  readonly index: number;
}): ReactNode {
  const { category, title, why } = recommendation;
  const Icon = categoryIcons[category];
  return (
    <li
      id={`recommendation-${index}`}
      className={styles.recommendation}
      data-tone={tones[index % tones.length]}
    >
      <span className={styles.recommendationCategory}>
        <Icon aria-hidden="true" />
        {t(`TimeTracker.Recommendations.Category.${category}`)}
      </span>
      <h3 className={styles.recommendationTitle}>{title}</h3>
      <span className={styles.recommendationSaving}>
        <span className={styles.recommendationSavedLabel}>
          {t('TimeTracker.Recommendations.Saved')}
        </span>
        <span className={styles.recommendationSavedValue}>
          <strong>{savingRange(recommendation)}</strong>
          <span>{t('TimeTracker.Recommendations.Unit')}</span>
        </span>
      </span>
      <details className={styles.recommendationWhy}>
        <summary>{t('TimeTracker.Recommendations.Why')}</summary>
        <p>{why}</p>
      </details>
    </li>
  );
}

/** Nothing to recommend yet: a plain note that more activity brings recommendations. */
function NothingYet(): ReactNode {
  return (
    <div id="recommendations-empty" className={styles.recommendationsEmpty} role="status">
      <span className={styles.recommendationsEmptyIcon} aria-hidden="true">
        <Sparkles />
      </span>
      <div>
        <h3>{t('TimeTracker.Recommendations.Empty.Title')}</h3>
        <p>{t('TimeTracker.Recommendations.Empty')}</p>
      </div>
    </div>
  );
}

/**
 * "Insights & recommendations": up to three ways to save time, from the work of the last 30 days
 * that comes back. Each card gives its category, a title, the saving in minutes a week, and a
 * "Why?" with the reason and the assumptions the saving rests on. An agent that cannot give
 * recommendations leaves the card out.
 */
export function RecommendationsView({
  state,
}: {
  readonly state: RecommendationsState;
}): ReactNode {
  if (state.kind === 'unavailable') {
    return null;
  }
  const cards = state.kind === 'ready' ? state.recommendations : [];
  return (
    <div id="recommendations" className={styles.recommendations}>
      <WidgetCard
        title={t('TimeTracker.Recommendations')}
        period={cards.length > 0 ? t('TimeTracker.Recommendations.Period') : undefined}
        icon={<Sparkles />}
      >
        {state.kind === 'working' ? (
          <Spinner
            id="recommendations-working"
            aria-live="polite"
            label={t('TimeTracker.Recommendations.Working')}
          />
        ) : cards.length === 0 ? (
          <NothingYet />
        ) : (
          <>
            <ul className={styles.recommendationList}>
              {cards.map((recommendation, index) => (
                <RecommendationTile
                  key={`${recommendation.category}-${recommendation.activity}`}
                  recommendation={recommendation}
                  index={index}
                />
              ))}
            </ul>
            <details className={styles.recommendationsAbout}>
              <summary>{t('TimeTracker.Recommendations.About')}</summary>
              <p>{t('TimeTracker.Recommendations.About.Text')}</p>
            </details>
          </>
        )}
      </WidgetCard>
    </div>
  );
}

/** The recommendations card of My tracker, with the recommendations the agent gives. */
export function RecommendationsCard(): ReactNode {
  return <RecommendationsView state={useRecommendations()} />;
}
