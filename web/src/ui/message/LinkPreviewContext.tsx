import { createContext, useContext } from "react";
import type { LinkPreview } from "../../api/generated/LinkPreview";

export interface LinkPreviewContextValue {
  enabled: boolean;
  fetchPreview: (url: string) => Promise<LinkPreview | null>;
}

const DISABLED: LinkPreviewContextValue = {
  enabled: false,
  fetchPreview: () => Promise.resolve(null),
};

export const LinkPreviewContext = createContext<LinkPreviewContextValue>(DISABLED);

export function useLinkPreviewContext(): LinkPreviewContextValue {
  return useContext(LinkPreviewContext);
}
