// Words that were typed for a role and not saved, kept while Rook runs, so that
// leaving the page loses none.
import type { RoleId } from "./protocol";

export const drafts = $state<Partial<Record<RoleId, string>>>({});
