// Ill-formed (a template name without arguments before ::~); -fkiln-dump-written-refs reports an internal check failure.
namespace both { template <class T> struct U { int m(); }; }
template <class T> void s(T *t) { t->both::U::~U(); }
