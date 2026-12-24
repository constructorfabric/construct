import { t } from '../../translation';
import { reads } from './bridge';
import { queryOptions } from '@tanstack/react-query';
export function rosterOptions(after: string | null) {
  return queryOptions({
    queryKey: ['phones', 'roster', after],
    queryFn: async () => {
      const reply = await reads()
        .listPhones(after)
        .catch(() => {
          throw new Error(t('PhonePairing.ListFailed'));
        });
      if (!reply.ok) throw new Error(reply.error);
      return reply;
    },
    gcTime: 0,
  });
}
