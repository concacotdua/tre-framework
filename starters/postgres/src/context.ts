// The subset of Tre's route context used by this starter.
export interface NotesContext {
  params: Record<string, string>;
  query: Record<string, string>;
  form: { all(): Record<string, string> };
  pg: {
    query<Row>(sql: string, params?: unknown[]): Promise<Row[]>;
    queryOne<Row>(sql: string, params?: unknown[]): Promise<Row | null>;
    execute(sql: string, params?: unknown[]): Promise<number>;
  };
  flash(location: string, message: string): { redirect: string; status: number };
  redirect(location: string): { redirect: string; status: number };
}
