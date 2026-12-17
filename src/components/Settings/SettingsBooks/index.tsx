import Button from '@app/components/Common/Button';
import LoadingSpinner from '@app/components/Common/LoadingSpinner';
import PageTitle from '@app/components/Common/PageTitle';
import SensitiveInput from '@app/components/Common/SensitiveInput';
import useToasts from '@app/hooks/useToasts';
import globalMessages from '@app/i18n/globalMessages';
import defineMessages from '@app/utils/defineMessages';
import { ArrowDownOnSquareIcon, BeakerIcon } from '@heroicons/react/24/outline';
import type { BookSettings } from '@server/lib/settings';
import axios from 'axios';
import { Field, Form, Formik } from 'formik';
import { useCallback, useEffect, useRef, useState } from 'react';
import { useIntl } from 'react-intl';
import useSWR, { mutate } from 'swr';

const messages = defineMessages('components.Settings.SettingsBooks', {
  books: 'Audiobooks',
  booksdescription:
    'Let people request audiobooks. Listenarr searches for and downloads them.',
  listenarr: 'Listenarr',
  enablelistenarr: 'Turn On Audiobook Requests',
  address: 'Address',
  listenarraddresstip: 'Such as http://192.168.1.10:4545',
  listenarrkeytip: 'In Listenarr, under Settings',
  externaladdress: 'External Address',
  externaladdresstip:
    'Used for links, when people open it at another address than the one above',
  apikey: 'API Key',
  qualityprofile: 'Quality Profile',
  listenarrdefault: 'Default in Listenarr',
  folder: 'Folder',
  searchnow: 'Search Right Away',
  searchnowtip: 'Look for a download as soon as a request is approved',
  audiobookshelf: 'Audiobookshelf',
  audiobookshelfdescription:
    'Seerr looks here for books you already have, so nobody requests them again.',
  enableaudiobookshelf: 'Check Audiobookshelf',
  audiobookshelfaddresstip: 'Such as http://192.168.1.10:13378',
  audiobookshelfkeytip: 'In Audiobookshelf, under Settings, API Keys',
  requests: 'Requests',
  autoapprove: 'Approve All Audiobook Requests',
  autoapprovetip:
    'Without this, requests wait for somebody who can approve them',
  limit: 'Books Each Person Can Request',
  limittip: '0 for no limit. People who manage requests have no limit.',
  days: 'In This Many Days',
  testlistenarr: 'Test Listenarr',
  testaudiobookshelf: 'Test Audiobookshelf',
  testing: 'Testing…',
  listenarrworks: 'Connected to Listenarr.',
  audiobookshelfworks:
    'Connected to Audiobookshelf. It has {count, plural, one {# audiobook} other {# audiobooks}}.',
  saved: 'The audiobook settings were saved.',
  notsaved: 'The settings were not saved.',
  tofindprofiles: 'Test Listenarr to see its profiles and folders.',
});

interface ListenarrOptions {
  qualityProfiles: { id: number; name: string }[];
  rootFolders: { id: number; name: string; path: string }[];
}

const errorMessage = (e: unknown): string | undefined =>
  axios.isAxiosError(e) ? e.response?.data?.message : undefined;

interface RowProps {
  id: string;
  label: string;
  tip?: string;
  isCheckbox?: boolean;
  children: React.ReactNode;
}

const Row = ({ id, label, tip, isCheckbox, children }: RowProps) => (
  <div className="form-row">
    <label
      htmlFor={id}
      className={isCheckbox ? 'checkbox-label' : 'text-label'}
    >
      {label}
      {tip && <span className="label-tip">{tip}</span>}
    </label>
    <div className="form-input-area">
      <div className="form-input-field">{children}</div>
    </div>
  </div>
);

const SettingsBooks = () => {
  const intl = useIntl();
  const { addToast } = useToasts();
  const { data, mutate: revalidate } = useSWR<BookSettings>(
    '/api/v1/settings/books'
  );
  const [options, setOptions] = useState<ListenarrOptions>();
  const [testing, setTesting] = useState<'listenarr' | 'audiobookshelf'>();
  const hasLoadedOptions = useRef(false);

  const showError = useCallback(
    (e: unknown, fallback: string) =>
      addToast(errorMessage(e) ?? fallback, {
        appearance: 'error',
        autoDismiss: true,
      }),
    [addToast]
  );

  // The names of the saved profile and folder come from Listenarr
  useEffect(() => {
    if (!data?.listenarr.enabled || hasLoadedOptions.current) {
      return;
    }
    hasLoadedOptions.current = true;
    axios
      .post<ListenarrOptions>('/api/v1/settings/books/listenarr/test', {
        url: data.listenarr.url,
        apiKey: data.listenarr.apiKey,
      })
      .then((response) => setOptions(response.data))
      .catch((e) => showError(e, intl.formatMessage(globalMessages.error)));
  }, [data, intl, showError]);

  if (!data) {
    return <LoadingSpinner />;
  }

  const test = async (
    service: 'listenarr' | 'audiobookshelf',
    connection: { url: string; apiKey: string }
  ) => {
    setTesting(service);

    try {
      const response = await axios.post(
        `/api/v1/settings/books/${service}/test`,
        { url: connection.url, apiKey: connection.apiKey }
      );

      if (service === 'listenarr') {
        setOptions(response.data);
      }
      addToast(
        service === 'listenarr'
          ? intl.formatMessage(messages.listenarrworks)
          : intl.formatMessage(messages.audiobookshelfworks, {
              count: response.data.bookCount,
            }),
        { appearance: 'success', autoDismiss: true }
      );
    } catch (e) {
      showError(e, intl.formatMessage(globalMessages.error));
    } finally {
      setTesting(undefined);
    }
  };

  return (
    <>
      <PageTitle
        title={[
          intl.formatMessage(messages.books),
          intl.formatMessage(globalMessages.settings),
        ]}
      />
      <h2 className="heading">{intl.formatMessage(messages.books)}</h2>
      <p className="description">
        {intl.formatMessage(messages.booksdescription)}
      </p>
      <Formik
        initialValues={data}
        enableReinitialize
        onSubmit={async (values) => {
          try {
            await axios.post('/api/v1/settings/books', {
              ...values,
              listenarr: {
                ...values.listenarr,
                qualityProfileId:
                  Number(values.listenarr.qualityProfileId) || null,
              },
              quota: {
                quotaLimit: Number(values.quota.quotaLimit) || 0,
                quotaDays: Number(values.quota.quotaDays) || 0,
              },
            });
            mutate('/api/v1/settings/public');
            addToast(intl.formatMessage(messages.saved), {
              appearance: 'success',
              autoDismiss: true,
            });
            revalidate();
          } catch (e) {
            showError(e, intl.formatMessage(messages.notsaved));
          }
        }}
      >
        {({ values, isSubmitting, setFieldValue }) => (
          <Form>
            <section className="section" aria-labelledby="listenarr-settings">
              <h3 id="listenarr-settings" className="text-xl font-bold">
                {intl.formatMessage(messages.listenarr)}
              </h3>
              <Row
                id="listenarr.enabled"
                label={intl.formatMessage(messages.enablelistenarr)}
                isCheckbox
              >
                <Field
                  type="checkbox"
                  id="listenarr.enabled"
                  name="listenarr.enabled"
                />
              </Row>
              <Row
                id="listenarr.url"
                label={intl.formatMessage(messages.address)}
                tip={intl.formatMessage(messages.listenarraddresstip)}
              >
                <Field
                  type="text"
                  inputMode="url"
                  autoCapitalize="none"
                  id="listenarr.url"
                  name="listenarr.url"
                />
              </Row>
              <Row
                id="listenarr.apiKey"
                label={intl.formatMessage(messages.apikey)}
                tip={intl.formatMessage(messages.listenarrkeytip)}
              >
                <SensitiveInput
                  as="field"
                  id="listenarr.apiKey"
                  name="listenarr.apiKey"
                />
              </Row>
              <Row
                id="listenarr.externalUrl"
                label={intl.formatMessage(messages.externaladdress)}
                tip={intl.formatMessage(messages.externaladdresstip)}
              >
                <Field
                  type="text"
                  inputMode="url"
                  autoCapitalize="none"
                  id="listenarr.externalUrl"
                  name="listenarr.externalUrl"
                />
              </Row>
              <div className="mt-6">
                <Button
                  type="button"
                  aria-disabled={!!testing}
                  onClick={() =>
                    !testing && test('listenarr', values.listenarr)
                  }
                >
                  <BeakerIcon />
                  <span>
                    {intl.formatMessage(
                      testing === 'listenarr'
                        ? messages.testing
                        : messages.testlistenarr
                    )}
                  </span>
                </Button>
              </div>
              <Row
                id="listenarr.qualityProfileId"
                label={intl.formatMessage(messages.qualityprofile)}
                tip={
                  options
                    ? undefined
                    : intl.formatMessage(messages.tofindprofiles)
                }
              >
                <Field
                  as="select"
                  id="listenarr.qualityProfileId"
                  name="listenarr.qualityProfileId"
                  value={values.listenarr.qualityProfileId ?? ''}
                >
                  <option value="">
                    {intl.formatMessage(messages.listenarrdefault)}
                  </option>
                  {options?.qualityProfiles.map((profile) => (
                    <option key={profile.id} value={profile.id}>
                      {profile.name}
                    </option>
                  ))}
                </Field>
              </Row>
              <Row
                id="listenarr.rootFolder"
                label={intl.formatMessage(messages.folder)}
              >
                <Field
                  as="select"
                  id="listenarr.rootFolder"
                  name="listenarr.rootFolder"
                >
                  <option value="">
                    {intl.formatMessage(messages.listenarrdefault)}
                  </option>
                  {values.listenarr.rootFolder &&
                    !options?.rootFolders.some(
                      (folder) => folder.path === values.listenarr.rootFolder
                    ) && (
                      <option value={values.listenarr.rootFolder}>
                        {values.listenarr.rootFolder}
                      </option>
                    )}
                  {options?.rootFolders.map((folder) => (
                    <option key={folder.id} value={folder.path}>
                      {folder.name === folder.path
                        ? folder.path
                        : `${folder.name} (${folder.path})`}
                    </option>
                  ))}
                </Field>
              </Row>
              <Row
                id="listenarr.searchNow"
                label={intl.formatMessage(messages.searchnow)}
                tip={intl.formatMessage(messages.searchnowtip)}
                isCheckbox
              >
                <Field
                  type="checkbox"
                  id="listenarr.searchNow"
                  name="listenarr.searchNow"
                />
              </Row>
            </section>
            <section
              className="section"
              aria-labelledby="audiobookshelf-settings"
            >
              <h3 id="audiobookshelf-settings" className="text-xl font-bold">
                {intl.formatMessage(messages.audiobookshelf)}
              </h3>
              <p className="description">
                {intl.formatMessage(messages.audiobookshelfdescription)}
              </p>
              <Row
                id="audiobookshelf.enabled"
                label={intl.formatMessage(messages.enableaudiobookshelf)}
                isCheckbox
              >
                <Field
                  type="checkbox"
                  id="audiobookshelf.enabled"
                  name="audiobookshelf.enabled"
                />
              </Row>
              <Row
                id="audiobookshelf.url"
                label={intl.formatMessage(messages.address)}
                tip={intl.formatMessage(messages.audiobookshelfaddresstip)}
              >
                <Field
                  type="text"
                  inputMode="url"
                  autoCapitalize="none"
                  id="audiobookshelf.url"
                  name="audiobookshelf.url"
                />
              </Row>
              <Row
                id="audiobookshelf.apiKey"
                label={intl.formatMessage(messages.apikey)}
                tip={intl.formatMessage(messages.audiobookshelfkeytip)}
              >
                <SensitiveInput
                  as="field"
                  id="audiobookshelf.apiKey"
                  name="audiobookshelf.apiKey"
                />
              </Row>
              <Row
                id="audiobookshelf.externalUrl"
                label={intl.formatMessage(messages.externaladdress)}
                tip={intl.formatMessage(messages.externaladdresstip)}
              >
                <Field
                  type="text"
                  inputMode="url"
                  autoCapitalize="none"
                  id="audiobookshelf.externalUrl"
                  name="audiobookshelf.externalUrl"
                />
              </Row>
              <div className="mt-6">
                <Button
                  type="button"
                  aria-disabled={!!testing}
                  onClick={() =>
                    !testing && test('audiobookshelf', values.audiobookshelf)
                  }
                >
                  <BeakerIcon />
                  <span>
                    {intl.formatMessage(
                      testing === 'audiobookshelf'
                        ? messages.testing
                        : messages.testaudiobookshelf
                    )}
                  </span>
                </Button>
              </div>
            </section>
            <section className="section" aria-labelledby="request-settings">
              <h3 id="request-settings" className="text-xl font-bold">
                {intl.formatMessage(messages.requests)}
              </h3>
              <Row
                id="autoApprove"
                label={intl.formatMessage(messages.autoapprove)}
                tip={intl.formatMessage(messages.autoapprovetip)}
                isCheckbox
              >
                <Field type="checkbox" id="autoApprove" name="autoApprove" />
              </Row>
              <Row
                id="quota.quotaLimit"
                label={intl.formatMessage(messages.limit)}
                tip={intl.formatMessage(messages.limittip)}
              >
                <Field
                  type="text"
                  inputMode="numeric"
                  className="short"
                  id="quota.quotaLimit"
                  name="quota.quotaLimit"
                  onChange={(e: React.ChangeEvent<HTMLInputElement>) =>
                    setFieldValue(
                      'quota.quotaLimit',
                      e.target.value.replace(/\D/g, '')
                    )
                  }
                />
              </Row>
              <Row
                id="quota.quotaDays"
                label={intl.formatMessage(messages.days)}
              >
                <Field
                  type="text"
                  inputMode="numeric"
                  className="short"
                  id="quota.quotaDays"
                  name="quota.quotaDays"
                  onChange={(e: React.ChangeEvent<HTMLInputElement>) =>
                    setFieldValue(
                      'quota.quotaDays',
                      e.target.value.replace(/\D/g, '')
                    )
                  }
                />
              </Row>
            </section>
            <div className="actions">
              <div className="flex justify-end">
                <Button
                  type="submit"
                  buttonType="primary"
                  aria-disabled={isSubmitting}
                >
                  <ArrowDownOnSquareIcon />
                  <span>
                    {intl.formatMessage(
                      isSubmitting ? globalMessages.saving : globalMessages.save
                    )}
                  </span>
                </Button>
              </div>
            </div>
          </Form>
        )}
      </Formik>
    </>
  );
};

export default SettingsBooks;
