module;
#define OP operator
export module opmacro_mod;
export namespace om {
struct R { bool operator==(const R&) const = default; operator int() const { return 0; } };
inline bool eq(R a, R b) { return a.OP==(b); }
inline int conv(R a) { return a.OP int(); }
inline auto ptr() { return &R::OP==; }
} // namespace om
