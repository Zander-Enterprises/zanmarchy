// Where the Git page's top row takes the Promote button from the branch control,
// which alone knows how far GitHub is behind.
export const PROMOTE_PLACE = "git-promote-place";

export type PromotePlace = () => HTMLElement | undefined;
