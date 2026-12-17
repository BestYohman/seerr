import type { MediaRequestStatus, MediaStatus } from '@server/constants/media';
import type { BookSeriesEntry } from '@server/entity/Book';
import type { User } from '@server/entity/User';
import type { PaginatedResponse } from './common';
import type { QuotaStatus } from './userInterfaces';

export interface BookDownload {
  /** Listenarr's word for it: downloading, queued, paused, completed, failed */
  status: string;
  progress: number;
}

export interface BookResult {
  asin: string;
  title: string;
  subtitle?: string;
  authors: string[];
  narrators: string[];
  series: BookSeriesEntry[];
  description?: string;
  imageUrl?: string;
  releaseDate?: string;
  runtimeMinutes?: number;
  language?: string;
  abridged?: boolean;
  status: MediaStatus;
  /** Where the copy is that makes this book available */
  foundIn?: 'listenarr' | 'audiobookshelf';
  /**
   * The copy in Audiobookshelf has this title and author, but may be another
   * recording, so this one can still be requested.
   */
  similarCopyOnly?: boolean;
  download?: BookDownload;
}

export interface BookSearchResponse {
  results: BookResult[];
  /** Books somebody already has may be missing their "available" mark */
  audiobookshelfUnavailable: boolean;
}

export interface BookDetailsResponse extends BookResult {
  requests: BookRequestResult[];
  audiobookshelfUrl?: string;
  listenarrUrl?: string;
  audiobookshelfUnavailable: boolean;
}

export interface BookRequestResult {
  id: number;
  status: MediaRequestStatus;
  createdAt: Date;
  updatedAt: Date;
  failureReason?: string | null;
  book: BookResult;
  requestedBy: Partial<User>;
  modifiedBy?: Partial<User>;
}

export interface BookRequestsResponse extends PaginatedResponse {
  results: BookRequestResult[];
}

export interface BookRequestBody {
  asin: string;
  userId?: number;
  anotherRecording?: boolean;
}

export type BookQuotaResponse = QuotaStatus;
