// [temp.expl.spec], [namespace.unnamed] A header macro specializes
// a library method and a local class for its caller's type.
namespace legacy::lib {
template<class T> struct Probe { int n = 0; };
template<class T> struct Clock { static Probe<T>& probe(); };
}

#define MAKE_PROBE(T)                                             \
  namespace legacy::lib {                                         \
    template<> Probe<T>& Clock<T>::probe() {                      \
      static Probe<T> p;                                          \
      return p;                                                   \
    }                                                             \
    namespace {                                                   \
      template<class X> class Touch;                              \
      template<> class Touch<T> {                                 \
        static Touch<T> t_;                                       \
        Touch() { (void)Clock<T>::probe(); }                      \
      };                                                          \
      Touch<T> Touch<T>::t_;                                      \
    }                                                             \
  }

namespace legacy::proj { struct Tag {}; }
MAKE_PROBE(legacy::proj::Tag)
int main() { return legacy::lib::Clock<legacy::proj::Tag>::probe().n; }
