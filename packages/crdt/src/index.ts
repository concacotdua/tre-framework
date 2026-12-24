export interface CrdtRegister<T = unknown> {
  key: string;
  value: T | undefined;
  tombstone: boolean;
  clock: number;
  replicaId: string;
}

/**
 * Conflict-free LWW-Element-Map CRDT with Lamport clocks & delta sync.
 * Enables offline-first optimistic updates and deterministic convergence across clients and Gióng workers.
 */
export class SyncedStore<T extends Record<string, unknown>> {
  private clock = 0;
  private registers = new Map<string, CrdtRegister<unknown>>();

  constructor(public readonly replicaId: string, initial?: Partial<T>) {
    if (initial) {
      for (const [k, v] of Object.entries(initial)) {
        this.set(k as keyof T & string, v as T[keyof T & string]);
      }
    }
  }

  set<K extends keyof T & string>(key: K, value: T[K]): CrdtRegister<T[K]> {
    this.clock += 1;
    const reg: CrdtRegister<T[K]> = {
      key,
      value,
      tombstone: false,
      clock: this.clock,
      replicaId: this.replicaId,
    };
    this.registers.set(key, reg);
    return reg;
  }

  delete(key: keyof T & string): CrdtRegister<undefined> {
    this.clock += 1;
    const reg: CrdtRegister<undefined> = {
      key,
      value: undefined,
      tombstone: true,
      clock: this.clock,
      replicaId: this.replicaId,
    };
    this.registers.set(key, reg);
    return reg;
  }

  get<K extends keyof T & string>(key: K): T[K] | undefined {
    const reg = this.registers.get(key);
    if (!reg || reg.tombstone) return undefined;
    return reg.value as T[K];
  }

  snapshot(): Partial<T> {
    const out: Record<string, unknown> = {};
    for (const [k, reg] of this.registers) {
      if (!reg.tombstone) out[k] = reg.value;
    }
    return out as Partial<T>;
  }

  exportDelta(sinceClock = 0): CrdtRegister<unknown>[] {
    const out: CrdtRegister<unknown>[] = [];
    for (const reg of this.registers.values()) {
      if (reg.clock > sinceClock) out.push({ ...reg });
    }
    return out;
  }

  /** Commutative, associative, idempotent merge using (Lamport clock, replicaId) total order. */
  merge(deltas: readonly CrdtRegister<unknown>[]): number {
    let applied = 0;
    for (const incoming of deltas) {
      if (incoming.clock > this.clock) {
        this.clock = incoming.clock;
      }
      const existing = this.registers.get(incoming.key);
      const wins =
        !existing ||
        incoming.clock > existing.clock ||
        (incoming.clock === existing.clock && incoming.replicaId > existing.replicaId);
      if (wins) {
        this.registers.set(incoming.key, { ...incoming });
        applied += 1;
      }
    }
    return applied;
  }
}

export function createSyncedStore<T extends Record<string, unknown>>(
  replicaId: string,
  initial?: Partial<T>,
): SyncedStore<T> {
  return new SyncedStore<T>(replicaId, initial);
}
