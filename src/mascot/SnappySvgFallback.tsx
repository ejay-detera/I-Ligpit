import { SnappyPose } from "./snappyModel";

interface SnappySvgFallbackProps {
  pose: SnappyPose;
}

export function SnappySvgFallback({ pose }: SnappySvgFallbackProps) {
  const isSleeping = pose === "sleeping";
  const isExcited = pose === "drop_ready" || pose === "sorted";

  return (
    <svg
      className={`snappy-svg pose-${pose}`}
      viewBox="0 0 128 148"
      width="112"
      height="130"
      aria-hidden="true"
    >
      <rect
        x="34"
        y="12"
        width="18"
        height="22"
        rx="5"
        fill="#F08B33"
        stroke="#233046"
        strokeWidth="5"
        strokeLinejoin="round"
      />
      <rect
        x="51"
        y="6"
        width="18"
        height="28"
        rx="5"
        fill="#5DC28B"
        stroke="#233046"
        strokeWidth="5"
        strokeLinejoin="round"
      />

      <path
        d={isExcited ? "M22 76 Q6 60 18 44" : "M22 76 Q6 90 22 106"}
        fill="none"
        stroke="#233046"
        strokeWidth="5.5"
        strokeLinecap="round"
      />
      <path
        d={isExcited ? "M106 76 Q122 60 110 44" : "M106 76 Q122 90 106 106"}
        fill="none"
        stroke="#233046"
        strokeWidth="5.5"
        strokeLinecap="round"
      />

      <path
        d="M44 116 V134 H32"
        fill="none"
        stroke="#233046"
        strokeWidth="5.5"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
      <path
        d="M84 116 V134 H96"
        fill="none"
        stroke="#233046"
        strokeWidth="5.5"
        strokeLinecap="round"
        strokeLinejoin="round"
      />

      <rect
        x="20"
        y="28"
        width="88"
        height="88"
        rx="22"
        fill="#6BA5F7"
        stroke="#233046"
        strokeWidth="5.5"
        strokeLinejoin="round"
      />
      <line x1="22" y1="88" x2="106" y2="88" stroke="#233046" strokeWidth="4.5" />

      {isSleeping ? (
        <>
          <path d="M40 58 Q48 63 56 58" fill="none" stroke="#233046" strokeWidth="5" strokeLinecap="round" />
          <path d="M72 58 Q80 63 88 58" fill="none" stroke="#233046" strokeWidth="5" strokeLinecap="round" />
        </>
      ) : (
        <>
          <circle cx="48" cy="58" r="8.5" fill="#233046" />
          <circle cx="51" cy="55" r="3" fill="#FFFFFF" />
          <circle cx="80" cy="58" r="8.5" fill="#233046" />
          <circle cx="83" cy="55" r="3" fill="#FFFFFF" />
        </>
      )}

      <ellipse cx="35" cy="70" rx="8" ry="4.8" fill="#FF9EAB" />
      <ellipse cx="93" cy="70" rx="8" ry="4.8" fill="#FF9EAB" />

      {pose === "drop_ready" || pose === "needs_review" ? (
        <circle cx="64" cy="71" r="5" fill="none" stroke="#233046" strokeWidth="4" />
      ) : (
        <path
          d="M54 69 Q64 79 74 69"
          fill="none"
          stroke="#233046"
          strokeWidth="4.8"
          strokeLinecap="round"
        />
      )}

      {pose === "duplicate" && (
        <path
          d="M56 80 H82 L90 88 V116 H56 Z"
          fill="#FFFFFF"
          stroke="#233046"
          strokeWidth="4.5"
          strokeLinejoin="round"
          transform="rotate(9 72 98)"
        />
      )}
      <path
        d="M48 80 H72 L80 88 V118 H48 Z"
        fill="#FFFFFF"
        stroke="#233046"
        strokeWidth="4.5"
        strokeLinejoin="round"
      />
      <line x1="55" y1="98" x2="71" y2="98" stroke="#233046" strokeWidth="4" strokeLinecap="round" />
      <line x1="55" y1="107" x2="65" y2="107" stroke="#233046" strokeWidth="4" strokeLinecap="round" />
    </svg>
  );
}
