namespace std { template <class E> class initializer_list { const E *b; decltype(sizeof 0) n; public: constexpr const E *begin() const { return b; } constexpr decltype(sizeof 0) size() const { return n; } }; }
namespace N {
namespace { extern const int v; }
inline const std::initializer_list<int> m = {v + 1, 2, 3};
namespace { extern const int v = 4; }
}
using namespace N;
