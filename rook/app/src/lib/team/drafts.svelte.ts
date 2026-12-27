// Words that were typed for a role or a job and not used yet, kept while Rook runs, so that
// leaving the page loses none.
import type { RoleId } from "./protocol";

export const drafts = $state<Partial<Record<RoleId | "job", string>>>({});
