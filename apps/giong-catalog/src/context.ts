export interface CatalogContext {
  params: Record<string, string | undefined>;
  query: Record<string, string | undefined>;
  pg: {
    query<Row>(sql: string, params?: unknown[]): Promise<Row[]>;
    queryOne<Row>(sql: string, params?: unknown[]): Promise<Row | null>;
  };
}
