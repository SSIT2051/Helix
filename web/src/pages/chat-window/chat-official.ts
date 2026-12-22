import type {
  ChatMessagesPage,
  OfficialMessagesPage,
  UserFriend,
} from "@types";

import type { ChatConversation } from "./chat-types";
import { toChatMessage } from "./chat-state.js";

const toSvgUrl = (svg: string) =>
  `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;

// The path of assets/icons/hydra.svg, white on a dark square.
const HYDRA_LOGO_PATHS = `
      <path d="M27.363,39.488 C27.459,39.401 27.454,37.797 27.357,37.571 C27.301,37.441 27.017,37.420 25.301,37.420 L23.311,37.420L23.311,35.179 L23.311,32.939L23.660,32.354 C23.939,31.886 24.914,30.948 28.547,27.654 C31.503,24.973 33.197,23.364 33.408,23.038 C33.586,22.763 33.835,22.252 33.963,21.902 L34.195,21.266L39.146,21.226 C43.943,21.187 44.118,21.179 44.785,20.970 C45.782,20.659 46.384,20.364 47.028,19.870 C48.298,18.897 48.930,18.011 49.318,16.661 C49.865,14.755 49.224,12.840 47.538,11.338 C46.097,10.056 44.733,9.547 42.700,9.531 L41.519,9.522L41.488,10.520 C41.453,11.659 41.462,11.672 42.271,11.674 C44.011,11.680 44.693,13.389 43.265,14.165 C42.934,14.344 42.718,14.355 39.256,14.355 C36.474,14.355 35.553,14.385 35.412,14.477 C35.254,14.580 35.230,14.735 35.257,15.505 L35.288,16.413L35.771,16.478 C36.471,16.571 41.445,16.564 42.654,16.468 C43.429,16.406 43.825,16.322 44.265,16.126 C44.982,15.806 45.777,15.078 46.097,14.446 C46.229,14.186 46.375,13.973 46.421,13.973 C46.559,13.973 46.836,14.931 46.836,15.408 C46.836,16.374 46.179,17.586 45.332,18.184 C45.106,18.343 44.639,18.592 44.294,18.735 L43.667,18.997L38.914,19.026 L34.160,19.056L34.160,16.765 L34.160,14.473L33.918,14.416 C33.595,14.339 28.631,14.339 27.998,14.416 L27.500,14.477L27.500,15.457 L27.500,16.437L27.836,16.497 C28.020,16.530 28.963,16.557 29.930,16.557 L31.689,16.557L31.689,18.841 C31.689,21.343 31.649,21.565 31.045,22.347 C30.863,22.583 28.784,24.509 26.425,26.629 L22.137,30.481L20.361,28.892 C19.116,27.778 18.521,27.172 18.369,26.866 C18.183,26.491 18.142,26.141 18.083,24.372 C18.021,22.553 17.992,22.308 17.832,22.271 C17.732,22.248 17.213,22.221 16.677,22.211 L15.703,22.194L15.627,22.501 C15.585,22.671 15.587,23.652 15.630,24.683 C15.749,27.540 15.876,27.791 18.395,30.126 C19.867,31.490 20.443,32.109 20.686,32.587 C20.740,32.692 20.808,34.286 20.839,36.128 L20.894,39.478L21.646,39.538 C22.669,39.621 27.260,39.580 27.363,39.488 Z M33.376,39.561 L34.020,39.501L34.081,36.213 C34.142,32.984 34.147,32.916 34.406,32.413 C34.603,32.029 35.140,31.468 36.551,30.173 C38.177,28.680 38.490,28.343 38.848,27.698 L39.263,26.951L39.263,24.601 L39.263,22.251L38.350,22.223 C36.853,22.176 36.953,22.072 36.951,23.664 C36.949,25.362 36.809,26.588 36.570,27.004 C36.469,27.180 35.598,28.034 34.634,28.902 L32.881,30.481L31.391,29.166 C30.571,28.442 29.851,27.850 29.792,27.850 C29.732,27.850 29.354,28.153 28.952,28.525 L28.220,29.200L28.589,29.554 C28.791,29.748 29.418,30.338 29.982,30.865 C31.107,31.918 31.327,32.178 31.471,32.623 L31.567,32.922L29.775,32.923 C28.790,32.924 27.875,32.950 27.742,32.982 C27.511,33.037 27.500,33.084 27.500,34.034 L27.500,35.027L29.541,35.027 L31.582,35.027L31.582,37.260 C31.582,38.489 31.614,39.522 31.654,39.557 C31.744,39.638 32.536,39.639 33.376,39.561 Z M26.242,25.629 L26.836,25.029L25.580,23.879 C24.274,22.683 23.749,22.084 23.549,21.559 L23.431,21.250L25.385,21.224 L27.339,21.198L27.369,20.181 C27.399,19.193 27.393,19.163 27.154,19.106 C27.020,19.074 26.099,19.047 25.110,19.046 L23.311,19.045L23.309,16.868 C23.308,15.664 23.262,14.626 23.205,14.547 C23.118,14.423 22.327,14.397 17.522,14.355 L11.941,14.308L11.654,14.068 C11.039,13.557 10.899,12.923 11.279,12.369 C11.543,11.983 12.088,11.677 12.515,11.675 C12.692,11.674 13.018,11.647 13.240,11.614 L13.643,11.555L13.643,10.570 L13.643,9.586L13.307,9.520 C12.924,9.445 11.564,9.537 10.850,9.687 C9.532,9.963 7.892,10.881 7.067,11.805 C6.102,12.887 5.492,14.613 5.625,15.886 C5.862,18.161 7.718,20.185 10.250,20.929 L11.118,21.184L15.415,21.191 L19.712,21.198L19.742,20.169 C19.759,19.604 19.759,19.134 19.742,19.126 C19.726,19.118 17.825,19.085 15.520,19.054 L11.327,18.997L10.614,18.684 C9.066,18.005 7.993,16.375 8.217,15.045 C8.298,14.565 8.575,13.876 8.686,13.879 C8.724,13.879 8.873,14.122 9.016,14.418 C9.343,15.090 10.111,15.785 10.913,16.134 C11.713,16.483 12.645,16.544 17.254,16.551 L20.811,16.557L20.888,18.973 C20.957,21.161 20.988,21.452 21.218,22.048 C21.592,23.016 22.099,23.631 23.742,25.108 C25.435,26.632 25.280,26.599 26.242,25.629 Z" fill-rule="evenodd"/>
`;

const OFFICIAL_AVATAR_URL = toSvgUrl(
  `<svg xmlns="http://www.w3.org/2000/svg" width="80" height="80" viewBox="0 0 80 80">
    <rect width="80" height="80" fill="#1c1c1c"/>
    <g transform="translate(14 16.5) scale(0.95)" fill="#ffffff">${HYDRA_LOGO_PATHS}</g>
  </svg>`
);

export const toOfficialFriend = (
  sender: OfficialMessagesPage["sender"]
): UserFriend => ({
  id: sender.id,
  displayName: sender.displayName,
  profileImageUrl: sender.profileImageUrl ?? OFFICIAL_AVATAR_URL,
  backgroundImageUrl: null,
  currentGame: null,
  isOnline: false,
  isOfficial: true,
});

// A Cloudflare error page once reached the launcher as API data, so the shape
// is checked before it can reach the conversation list.
export const isOfficialMessagesPage = (
  value: unknown
): value is OfficialMessagesPage => {
  const page = value as Partial<OfficialMessagesPage> | null;

  return (
    typeof page === "object" &&
    page !== null &&
    Array.isArray(page.messages) &&
    typeof page.sender?.id === "string" &&
    typeof page.sender.displayName === "string" &&
    Number.isSafeInteger(page.unreadCount)
  );
};

/** The official page in the shape the chat's history loading works with. */
export const toChatMessagesPage = (
  page: OfficialMessagesPage,
  afterSeq?: number
): ChatMessagesPage => ({
  messages: page.messages
    .filter(({ seq }) => afterSeq === undefined || seq > afterSeq)
    .map(({ id, seq, senderId, body, createdAt, attachments }) => ({
      seq,
      senderId,
      body,
      clientNonce: id,
      createdAt,
      attachments,
    })),
  hasMore: afterSeq === undefined && page.hasMoreBefore,
  canSend: false,
  lastReadSeq: 0,
  unreadCount: page.unreadCount,
});

/**
 * Replaces the official conversation with the latest page; older messages
 * page in again on scroll, so retracted ones never linger. With no visible
 * messages the row goes away.
 */
export const applyOfficialPage = (
  conversations: ChatConversation[],
  page: OfficialMessagesPage,
  createConversation: (friend: UserFriend) => ChatConversation
): ChatConversation[] => {
  const others = conversations.filter(
    ({ friend }) => friend.id !== page.sender.id
  );
  if (page.messages.length === 0) return others;

  const friend = toOfficialFriend(page.sender);
  const existing = conversations.find(
    (conversation) => conversation.friend.id === page.sender.id
  );
  const messages = toChatMessagesPage(page).messages.map((message) =>
    toChatMessage(message, friend.id, true)
  );

  return [
    {
      ...(existing ?? createConversation(friend)),
      friend,
      messages,
      unreadCount: page.unreadCount,
      canSend: false,
      loadState: "loaded",
      hasMoreBefore: page.hasMoreBefore,
      isLoadingOlder: false,
      gapAfterSeq: null,
    },
    ...others,
  ];
};
