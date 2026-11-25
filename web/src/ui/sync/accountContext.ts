import { createContext } from "react";
import type { SyncStatus } from "../../api/generated/SyncStatus";

export const AccountContext = createContext<{ status: SyncStatus; open: () => void } | null>(null);
