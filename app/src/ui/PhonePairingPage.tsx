import { reads } from './queries/bridge';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { currentClient } from './queries/client';
import { useShownError } from './queries/failure';
import { useCommands } from './queries/commands';
import { Alert, Button, Heading, Spinner, Text } from '@gears-frontx/ui-kit';
import { QRCodeSVG } from 'qrcode.react';
import { useEffect, useState } from 'react';
import type { ReactNode } from 'react';
import type { PairingOffer } from '../phone-protocol';
import { rosterOptions } from './queries/phones';
import { t } from '../translation';
import styles from './app.module.css';
import { BackHeader } from './components/BackHeader';
import { ButtonRow } from './components/ButtonRow';

type OfferState =
  | { readonly kind: 'opening' | 'ended' }
  | { readonly kind: 'available'; readonly offer: PairingOffer }
  | { readonly kind: 'failed'; readonly error: string };

export function PhonePairingPage({
  onBack,
  onClosed,
}: {
  readonly onBack: () => void;
  readonly onClosed: (failed: boolean) => void;
}): ReactNode {
  const commands = useCommands();
  const [pairing, setPairing] = useState<OfferState>({ kind: 'opening' });
  const [attempt, setAttempt] = useState(0);
  const client = useQueryClient();
  const [cursors, setCursors] = useState<readonly (string | null)[]>([null]);
  const [error, setError] = useState<string | null>(null);

  const [busy, setBusy] = useState<string | null>(null);

  const after = cursors.at(-1) ?? null;
  const options = rosterOptions(after);
  const roster = useQuery({ ...options, refetchInterval: 5000 });
  const { data: rosterPage = null } = roster;
  const listError = useShownError(roster)?.message ?? null;
  const next = rosterPage?.next ?? null;
  const { data: status } = useQuery({
    queryKey: ['phones', 'status', attempt],
    queryFn: () =>
      reads()
        .getPhonePairingStatus()
        .catch(() => null),
    enabled: pairing.kind === 'available',
    refetchInterval: 1000,
    gcTime: 0,
  });
  if (pairing.kind === 'available' && status?.ok && !status.active) setPairing({ kind: 'ended' });

  useEffect(() => {
    let active = true;
    void commands.openPhonePairing().then((result) => {
      if (!active) return;
      setPairing(
        result.ok ? { kind: 'available', offer: result } : { kind: 'failed', error: result.error },
      );
    });
    return () => {
      active = false;
    };
  }, [commands, attempt]);

  useEffect(
    () => () => {
      // The main process orders this after any open already sent, independently of the roster.
      void commands.closePhonePairing().then(
        (result) => onClosed(!result.ok),
        () => onClosed(true),
      );
    },
    [commands, onClosed],
  );

  useEffect(() => {
    if (pairing.kind !== 'available') return;
    const { offer } = pairing;
    const endOffer = () => {
      setPairing((current) =>
        current.kind === 'available' && current.offer === offer ? { kind: 'ended' } : current,
      );
    };
    const expiry = window.setTimeout(endOffer, Math.min(offer.expiresIn * 1000, 2_147_483_647));
    return () => window.clearTimeout(expiry);
  }, [pairing]);

  const showPage = setCursors;
  const unpair = async (id: string): Promise<void> => {
    setBusy(id);
    setError(null);
    const result = await commands.unpairPhone(id);
    if (!currentClient(client)) return;
    if (result.ok) {
      const filter = { queryKey: ['phones', 'roster'] };
      void client.cancelQueries(filter);
      client.setQueryData(options.queryKey, (page) =>
        page ? { ...page, phones: page.phones.filter((phone) => phone.id !== id) } : page,
      );
      void client.invalidateQueries(filter);
    } else setError(result.error);
    setBusy(null);
  };

  return (
    <div className={styles.phonePairing}>
      <BackHeader
        id="phone-pairing-back"
        title={t('PhonePairing.Title')}
        typography="display"
        onBack={onBack}
      />
      <Text tone="muted">{t('PhonePairing.Instructions')}</Text>
      {error !== null && (
        <Alert variant="destructive" role="alert">
          {error}
        </Alert>
      )}
      {pairing.kind === 'opening' && <Spinner label={t('PhonePairing.Loading')} />}
      {pairing.kind === 'available' && (
        <div className={styles.phonePairingDetails}>
          <QRCodeSVG
            id="phone-pairing-qr"
            value={pairing.offer.payload}
            size={200}
            marginSize={4}
            title={t('PhonePairing.QrLabel')}
          />
          <div>
            <p>
              {t('PhonePairing.Code')}:{' '}
              <strong id="phone-pairing-code">{pairing.offer.code}</strong>
            </p>
            <p>
              {t('PhonePairing.Address')}:{' '}
              <span id="phone-pairing-address">{pairing.offer.address}</span>
            </p>
          </div>
        </div>
      )}
      {pairing.kind === 'failed' && (
        <Alert variant="destructive" role="alert">
          {pairing.error}
        </Alert>
      )}
      {pairing.kind === 'ended' && <Text role="status">{t('PhonePairing.OfferEnded')}</Text>}
      {(pairing.kind === 'failed' || pairing.kind === 'ended') && (
        <Button
          onClick={() => {
            setPairing({ kind: 'opening' });
            setAttempt((current) => current + 1);
          }}
        >
          {t('PhonePairing.NewCode')}
        </Button>
      )}
      <section aria-labelledby="paired-phones-title">
        <Heading id="paired-phones-title" typography="heading-1" render={<h2 />}>
          {t('PhonePairing.PairedPhones')}
        </Heading>
        {listError !== null && (
          <Alert variant="destructive" role="alert">
            {listError}
          </Alert>
        )}
        {(cursors.length > 1 || next !== null) && (
          <ButtonRow>
            <Button
              variant="outline"
              disabled={cursors.length === 1 || busy !== null}
              onClick={() => showPage(cursors.slice(0, -1))}
            >
              {t('PhonePairing.Previous')}
            </Button>
            <Button
              variant="outline"
              disabled={next === null || busy !== null}
              onClick={() => {
                if (next !== null) showPage([...cursors, next]);
              }}
            >
              {t('PhonePairing.Next')}
            </Button>
          </ButtonRow>
        )}
        {rosterPage === null && listError === null && (
          <Spinner label={t('PhonePairing.ListLoading')} />
        )}
        {rosterPage?.phones.length === 0 && (
          <Text tone="muted">
            {t(after === null ? 'PhonePairing.Empty' : 'PhonePairing.EmptyPage')}
          </Text>
        )}
        <ul id="phone-pairing-list" className={styles.phoneList}>
          {rosterPage?.phones.map((phone) => {
            const pairedAt = new Date(phone.pairedAt * 1000);
            return (
              <li key={phone.id} className={styles.phoneRow}>
                <div>
                  <strong>{phone.name}</strong>
                  <p>
                    <time dateTime={pairedAt.toISOString()}>
                      {t('PhonePairing.PairedAt', {
                        date: pairedAt.toLocaleString(),
                      })}
                    </time>
                  </p>
                </div>
                <Button
                  variant="outline"
                  aria-label={t('PhonePairing.UnpairName', { name: phone.name })}
                  disabled={busy !== null}
                  loading={busy === phone.id}
                  onClick={() => void unpair(phone.id)}
                >
                  {t('PhonePairing.Unpair')}
                </Button>
              </li>
            );
          })}
        </ul>
      </section>
    </div>
  );
}
