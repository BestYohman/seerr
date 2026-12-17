import SettingsTabs from '@app/components/Common/SettingsTabs';
import useSettings from '@app/hooks/useSettings';
import defineMessages from '@app/utils/defineMessages';
import { useIntl } from 'react-intl';

const messages = defineMessages('components.RequestList.RequestTabs', {
  moviesandseries: 'Movies & Series',
  books: 'Books',
  label: 'Kind of request',
});

/** Book requests are kept apart, so this is how to get from one to the other. */
const RequestTabs = () => {
  const intl = useIntl();
  const { currentSettings } = useSettings();

  if (!currentSettings.booksEnabled) {
    return null;
  }

  return (
    <div className="mb-4">
      <SettingsTabs
        tabType="button"
        label={intl.formatMessage(messages.label)}
        settingsRoutes={[
          {
            text: intl.formatMessage(messages.moviesandseries),
            route: '/requests',
            regex: /^\/requests$/,
          },
          {
            text: intl.formatMessage(messages.books),
            route: '/requests/books',
            regex: /^\/requests\/books/,
          },
        ]}
      />
    </div>
  );
};

export default RequestTabs;
