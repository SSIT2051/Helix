import EpicLogo from "@renderer/assets/epic-integration-logo.svg?react";
import HydraIcon from "@renderer/assets/icons/hydra.svg?react";
import { SteamIcon } from "@renderer/components/steam-library-badge/steam-library-badge";
import type { LibrarySource } from "./library-category";
import "./source-icon.scss";

const HYDRA_ICON_VIEW_BOX = "0 0 55 49";
const HYDRA_ICON_BLEED = 0;

interface SourceIconProps {
  source: LibrarySource;
  size?: number;
}

export function SourceIcon({ source, size = 14 }: Readonly<SourceIconProps>) {
  if (source === "epic")
    return (
      <EpicLogo
        width={size}
        height={size}
        className="library-source-icon"
        aria-hidden="true"
      />
    );
  if (source === "steam") {
    return <SteamIcon size={size} className="library-source-icon" />;
  }

  return (
    <HydraIcon
      viewBox={HYDRA_ICON_VIEW_BOX}
      width={size + HYDRA_ICON_BLEED}
      height={size + HYDRA_ICON_BLEED}
      className="library-source-icon library-source-icon--hydra"
      aria-hidden="true"
    />
  );
}
