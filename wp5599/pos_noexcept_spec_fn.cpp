template<class T> constexpr bool yes(){return true;}
void g() noexcept(yes<int>());
static_assert(noexcept(g()));
