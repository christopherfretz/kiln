struct Refs { const int& a; const int& b; };
inline constexpr Refs refs{1, 1};
consteval const int* at() { return &refs.b; }
const int* use() { return at(); }
