template<class... T> void h() noexcept(([] { return sizeof(T) > 4; }() && ...)) {}
void u() { h<int, long>(); }
