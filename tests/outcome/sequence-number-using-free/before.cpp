template<class T> static constexpr int t() { return 1; }
namespace m { static int u(decltype([] { return 1; })); }
namespace lib { enum Mode { M = t<decltype([] { return 2; })>() }; }
using m::u;
