// Deliberate WP-4263 §2.4 D4 departure: `typeid(T)` in a dynamic initializer of
// a tagged variable template specialization.
//   clang 19 & 22: emits TWO `type_info` objects (`_ZTIZZ3recIiEivENUt_1gEvE1N`
//                  and `_ZTIZZ3recIiEivEN1L1gEvE1N`) for one type (clang bug)
//   kiln:          emits ONE `type_info` object (`_ZTIZZ3recIiEivEN1L1gEvE1N`)
//@ expect: ir
//@ std: c++20
//@ xfail(kiln): WP-4263 §2.4 D4 permanent deliberate departure (kiln emits single _ZTIZZ3recIiEivEN1L1gEvE1N, clang duplicates _ZTIZZ3recIiEivENUt_1gEvE1N)

namespace std {
class type_info {
public:
  virtual ~type_info();
};
}

extern int use_ti(const std::type_info &);
template <class T> int vti = use_ti(typeid(T));

template <class T> int rec() {
  typedef struct {
    int g() {
      struct N {};
      return vti<N> + use_ti(typeid(N));
    }
  } L;
  return L{}.g();
}

int entry() { return rec<int>(); }
