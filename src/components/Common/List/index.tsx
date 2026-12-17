import { withProperties } from '@app/utils/typeHelpers';

interface ListItemProps {
  title: string;
  className?: string;
  children: React.ReactNode;
}

const ListItem = ({ title, className, children }: ListItemProps) => {
  return (
    <div className="max-w-6xl py-4 sm:grid sm:grid-cols-3 sm:gap-4">
      <dt className="block text-sm font-bold text-gray-400">{title}</dt>
      <dd className="flex text-sm text-white sm:col-span-2 sm:mt-0">
        <span className={`flex-grow ${className}`}>{children}</span>
      </dd>
    </div>
  );
};

interface ListProps {
  title: string;
  subTitle?: string;
  children: React.ReactNode;
}

const List = ({ title, subTitle, children }: ListProps) => {
  return (
    <>
      <div>
        <h2 className="heading">{title}</h2>
        {subTitle && <p className="description">{subTitle}</p>}
      </div>
      <div className="section border-t border-gray-800">
        <dl className="divide-y divide-gray-800">{children}</dl>
      </div>
    </>
  );
};

export default withProperties(List, { Item: ListItem });
