// [lex.phases], [cpp.replace]: these trigraphs are active before C++17.
#if __cplusplus >= 201703L
#define TRI_SPLICE
#define TRI_BRACE
#define TRI_PASTE(a,b)
#define COMMENT
#define SPLICE
#else
#define TRI_SPLICE ??/
namespace evil {
#define TRI_BRACE ??<
#define TRI_PASTE(a,b) a ??=??= b
#define COMMENT /* first line
                 */ namespace evil {
#define SPLICE \
  namespace evil {
#endif

// All four sibling pairs have the same harmless replacement lists.
// Only CLEAN has no change to its macro state.
#ifdef OTHER
#define CLEAN switch (0) case 0: default:
#define LIVE_UNDEF switch (0) case 0: default:
#undef SKIPPED_UNDEF
#define SKIPPED_UNDEF switch (0) case 0: default:
#define STACK switch (0) case 0: default:
#else
#define CLEAN
#define LIVE_UNDEF
#define SKIPPED_UNDEF
#define STACK
#endif
#undef LIVE_UNDEF
#define LIVE_UNDEF
#pragma push_macro("STACK")
#pragma pop_macro("STACK")
