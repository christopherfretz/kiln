// Classes that complete a specialization while the module's image is read,
// before the operands of the alignment attributes are in (WP-5800).
export module template_redecl_held;
#define ALIGNED(n) __attribute__((aligned(n)))
#define BODY { char c; T i; }
export template <class T> struct ALIGNED(64) First;
export template <class T> struct First BODY;
export template <class T> struct ALIGNED(64) StrictFirst;
export template <class T> struct ALIGNED(16) StrictFirst BODY;
export template <class T> struct ALIGNED(16) StrictLast;
export template <class T> struct ALIGNED(64) StrictLast BODY;
export template <class T> struct ALIGNED(sizeof(T) * 8) DepFirst;
export template <class T> struct DepFirst BODY;
export template <class T> struct ALIGNED(64) DepLast;
export template <class T> struct ALIGNED(sizeof(T) * 2) DepLast BODY;
export struct HeldFirst { void *p; First<int> m; };
export struct HeldStrictFirst { void *p; StrictFirst<int> m; };
export struct HeldStrictLast { void *p; StrictLast<int> m; };
export struct HeldDepFirst { void *p; DepFirst<int> m; };
export struct HeldDepLast { void *p; DepLast<int> m; };

export template <class T> extern ALIGNED(64) T var;
export template <class T> T var = 1;
export template <class T> extern T var_later;
export template <class T> ALIGNED(64) T var_later = 1;
export struct S {
  template <class T> ALIGNED(sizeof(T) * 16) static T member;
};
template <class T> T S::member = 1;
