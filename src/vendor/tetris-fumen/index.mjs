// Adapted from tetris-fumen 1.1.3 (MIT). See THIRD_PARTY_NOTICES.md and
// third_party/tetris-fumen.LICENSE. The ESM port changes the read cursor in
// lib/buffer.mjs and empty field allocation in lib/inner_field.mjs.
import * as decoder_1 from "./lib/decoder.mjs";
import * as encoder_1 from "./lib/encoder.mjs";
import { Field, Mino } from "./lib/field.mjs";

export { Field, Mino };
export const decoder = {
    decode: function (data) {
        return (0, decoder_1.decode)(data);
    },
};
export const encoder = {
    encode: function (data) {
        return "v115@".concat((0, encoder_1.encode)(data));
    },
};
export default { Field, Mino, decoder, encoder };
