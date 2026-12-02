/**
 * One colour per MIDI channel: its dot above the lyrics (Sing, with more than one voice) and its key
 * in the legend. Dots are marks, not text, so they take these hues; each is bright enough on black.
 */
export const CHANNEL_COLORS = [
  "#ff6b6b", "#ffa94d", "#ffd43b", "#c0eb75", "#69db7c", "#38d9a9", "#3bc9db", "#4dabf7",
  "#748ffc", "#9775fa", "#da77f2", "#f783ac", "#e8590c", "#a9e34b", "#20c997", "#f06595",
];

export const channelColor = (ch: number) => CHANNEL_COLORS[ch % CHANNEL_COLORS.length];
