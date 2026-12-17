import ExternalAPI from '@server/api/externalapi';
import type { AudiobookshelfSettings } from '@server/lib/settings';

// A big library takes a while to list
const TIMEOUT = 60000;

export interface AudiobookshelfLibrary {
  id: string;
  name: string;
  mediaType: 'book' | 'podcast';
}

export interface AudiobookshelfItem {
  id: string;
  isMissing?: boolean;
  isInvalid?: boolean;
  media?: {
    numAudioFiles?: number;
    metadata?: {
      title?: string | null;
      subtitle?: string | null;
      authorName?: string | null;
      narratorName?: string | null;
      seriesName?: string | null;
      asin?: string | null;
    };
  };
}

class AudiobookshelfAPI extends ExternalAPI {
  constructor(settings: Pick<AudiobookshelfSettings, 'url' | 'apiKey'>) {
    super(
      `${settings.url.replace(/\/+$/, '')}/api`,
      {},
      {
        headers: { Authorization: `Bearer ${settings.apiKey}` },
        timeout: TIMEOUT,
      }
    );
  }

  public async getLibraries(): Promise<AudiobookshelfLibrary[]> {
    const { data } = await this.axios.get<{
      libraries?: AudiobookshelfLibrary[];
    }>('/libraries');

    if (!Array.isArray(data.libraries)) {
      throw new Error('Audiobookshelf did not answer with its libraries.');
    }

    return data.libraries;
  }

  /** Every audiobook in every library the API key can see. */
  public async getAudiobooks(): Promise<AudiobookshelfItem[]> {
    const libraries = (await this.getLibraries()).filter(
      (library) => library.mediaType === 'book'
    );
    const items: AudiobookshelfItem[] = [];

    for (const library of libraries) {
      const { data } = await this.axios.get<{
        results?: AudiobookshelfItem[];
      }>(`/libraries/${encodeURIComponent(library.id)}/items`, {
        params: { limit: 0, minified: 1 },
      });

      if (!Array.isArray(data.results)) {
        throw new Error('Audiobookshelf did not answer with a list of books.');
      }

      items.push(...data.results);
    }

    return items.filter(
      (item) =>
        !item.isMissing &&
        !item.isInvalid &&
        // an item can also be just an ebook
        (item.media?.numAudioFiles ?? 0) > 0
    );
  }
}

export default AudiobookshelfAPI;
