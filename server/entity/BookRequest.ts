import type { MediaRequestStatus } from '@server/constants/media';
import { DbAwareColumn, resolveDbType } from '@server/utils/DbColumnHelper';
import {
  Column,
  Entity,
  Index,
  ManyToOne,
  PrimaryGeneratedColumn,
  UpdateDateColumn,
} from 'typeorm';
import { Book } from './Book';
import { User } from './User';

@Entity()
export class BookRequest {
  @PrimaryGeneratedColumn()
  public id: number;

  @Column({ type: 'int' })
  @Index()
  public status: MediaRequestStatus;

  @ManyToOne(() => Book, (book) => book.requests, {
    eager: true,
    nullable: false,
    onDelete: 'CASCADE',
  })
  @Index()
  public book: Book;

  @ManyToOne(() => User, {
    eager: true,
    nullable: false,
    onDelete: 'CASCADE',
  })
  @Index()
  public requestedBy: User;

  @ManyToOne(() => User, {
    eager: true,
    nullable: true,
    onDelete: 'SET NULL',
  })
  public modifiedBy?: User | null;

  /**
   * Asked for although a copy with the same title is in Audiobookshelf, so that
   * copy does not complete this request.
   */
  @Column({ default: false })
  public anotherRecording: boolean;

  /** Why Listenarr did not take the book, for a failed request */
  @Column({ type: 'text', nullable: true })
  public failureReason?: string | null;

  @DbAwareColumn({ type: 'datetime', default: () => 'CURRENT_TIMESTAMP' })
  public createdAt: Date;

  @UpdateDateColumn({
    type: resolveDbType('datetime'),
    default: () => 'CURRENT_TIMESTAMP',
  })
  public updatedAt: Date;

  constructor(init?: Partial<BookRequest>) {
    Object.assign(this, init);
  }
}

export default BookRequest;
