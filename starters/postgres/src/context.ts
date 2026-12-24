// The subset of Tre's route context used by this starter.
export interface NotesContext {
  params: Record<string, string>;
  form: { text(name: string, bounds: { min: number; max: number }): string };
  pg: {
    query<Row>(sql: string, params?: unknown[]): Promise<Row[]>;
    queryOne<Row>(sql: string, params?: unknown[]): Promise<Row | null>;
    execute(sql: string, params?: unknown[]): Promise<number>;
  };
  redirect(location: string): { redirect: string; status: number };
}
