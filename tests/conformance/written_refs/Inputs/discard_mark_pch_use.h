#include "discard_mark.h"
using namespace dm;
template <class F> class ref;
template <class R> class ref<R()> {
public:
  template <class C, class = enable_if_t<is_convertible<result_t<C>, R>::value>>
  ref(C &&) {}
};
void begin(const char *, ref<Str()>);
void begin(const char *, ref<Meta()>);
static_assert(!is_convertible<Str, Meta>::value, "");
