template<class T> constexpr bool yes(){return true;}
decltype(static_cast<void(*)() noexcept(yes<int>())>(nullptr)) p;
static_assert(noexcept(p()));
