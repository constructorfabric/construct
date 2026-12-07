import { Badge, Spinner } from '@gears-frontx/ui-kit';
import { Lightbulb } from 'lucide-react';
import type { ReactNode } from 'react';
import type { Recommendation } from '../recommendations-protocol';
import { t } from '../translation';
import styles from './app.module.css';
import { useRecommendations } from './useRecommendations';
import type { RecommendationsState } from './useRecommendations';
import { WidgetCard } from './WidgetCard';

/** The saving of one card: a range in minutes a week, or one number when the ends are the same. */
export function savingText({ low, high }: Pick<Recommendation, 'low' | 'high'>): string {
  return low === high
    ? t('TimeTracker.Recommendations.Saving.One', { minutes: high })
    : t('TimeTracker.Recommendations.Saving', { low, high });
}

function RecommendationRow({
  recommendation,
  index,
}: {
  readonly recommendation: Recommendation;
  readonly index: number;
}): ReactNode {
  const { category, title, caption, why } = recommendation;
  return (
    <li id={`recommendation-${index}`} className={styles.recommendation}>
      <span className={styles.recommendationHead}>
        <Badge variant="secondary">{t(`TimeTracker.Recommendations.Category.${category}`)}</Badge>
        <span className={styles.recommendationSaving}>{savingText(recommendation)}</span>
      </span>
      <span className={styles.recommendationTitle}>{title}</span>
      <span className={styles.spentSub}>{caption}</span>
      <details className={styles.recommendationWhy}>
        <summary>{t('TimeTracker.Recommendations.Why')}</summary>
        <p>{why}</p>
      </details>
    </li>
  );
}

/**
 * "Recommendations": up to three ways to save time, from the work of the last 30 days that comes
 * back. Each card gives its category, a title and a caption, the saving in minutes a week, and a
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
  return (
    <div id="recommendations" className={styles.recommendations}>
      <WidgetCard title={t('TimeTracker.Recommendations')} icon={<Lightbulb />}>
        {state.kind === 'working' ? (
          <Spinner id="recommendations-working" label={t('TimeTracker.Recommendations.Working')} />
        ) : state.recommendations.length === 0 ? (
          <p id="recommendations-empty" className={styles.tableEmpty}>
            {t('TimeTracker.Recommendations.Empty')}
          </p>
        ) : (
          <ul className={styles.recommendationList}>
            {state.recommendations.map((recommendation, index) => (
              <RecommendationRow
                key={`${recommendation.category}-${recommendation.activity}`}
                recommendation={recommendation}
                index={index}
              />
            ))}
          </ul>
        )}
      </WidgetCard>
    </div>
  );
}

/** The recommendations card of My tracker, with the recommendations the agent gives. */
export function RecommendationsCard(): ReactNode {
  return <RecommendationsView state={useRecommendations()} />;
}
