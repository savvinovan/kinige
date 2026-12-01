import type { CredentialAction } from "./generated/CredentialAction";
import type { CredentialOptions } from "./generated/CredentialOptions";
import type { CredentialResult } from "./generated/CredentialResult";

export interface SyncCredentialsApi {
  status(): Promise<CredentialOptions>;
  act(action: CredentialAction): Promise<CredentialResult>;
}
