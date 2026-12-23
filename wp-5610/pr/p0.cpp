struct L { int m; bool operator!=(const L&) const; };
constexpr bool operator==(const L&, const L&) { return false; }
bool L::operator!=(const L&) const = default;   // was: would delete it after its first declaration
