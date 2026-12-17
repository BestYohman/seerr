import { MediaStatus } from '@server/constants/media';
import { DbAwareColumn, resolveDbType } from '@server/utils/DbColumnHelper';
import {
  Column,
  Entity,
  Index,
  OneToMany,
  PrimaryGeneratedColumn,
  UpdateDateColumn,
} from 'typeorm';
import { BookRequest } from './BookRequest';

export interface BookSeriesEntry {
  asin?: string;
  name: string;
  position?: string;
}

/**
 * An audiobook somebody requested. Books live in their own tables rather than in
 * `media`, which is built around TMDB ids that books do not have.
 */
@Entity()
export class Book {
  @PrimaryGeneratedColumn()
  public id: number;

  @Column({ type: 'varchar', unique: true })
  public asin: string;

  @Column({ type: 'varchar' })
  public title: string;

  @Column({ type: 'varchar', nullable: true })
  public subtitle?: string | null;

  @Column({ type: 'simple-json' })
  public authors: string[];

  @Column({ type: 'simple-json' })
  public narrators: string[];

  @Column({ type: 'simple-json' })
  public series: BookSeriesEntry[];

  @Column({ type: 'text', nullable: true })
  public description?: string | null;

  @Column({ type: 'varchar', nullable: true })
  public imageUrl?: string | null;

  @Column({ type: 'varchar', nullable: true })
  public releaseDate?: string | null;

  @Column({ type: 'int', nullable: true })
  public runtimeMinutes?: number | null;

  @Column({ type: 'varchar', nullable: true })
  public language?: string | null;

  @Column({ type: 'int', default: MediaStatus.UNKNOWN })
  @Index()
  public status: MediaStatus;

  @Column({ type: 'int', nullable: true })
  public listenarrId?: number | null;

  @Column({ type: 'varchar', nullable: true })
  public audiobookshelfId?: string | null;

  @OneToMany(() => BookRequest, (request) => request.book)
  public requests?: BookRequest[];

  @DbAwareColumn({ type: 'datetime', default: () => 'CURRENT_TIMESTAMP' })
  public createdAt: Date;

  @UpdateDateColumn({
    type: resolveDbType('datetime'),
    default: () => 'CURRENT_TIMESTAMP',
  })
  public updatedAt: Date;

  constructor(init?: Partial<Book>) {
    Object.assign(this, init);
  }
}

export default Book;
