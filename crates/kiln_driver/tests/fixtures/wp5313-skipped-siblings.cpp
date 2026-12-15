#if 0
#define SIMPLE 1
#define PAIR(x,y) ((y) + (x))
#define ZERO() 1
#define ALT 0
#define INDIRECT (ALT + 1)
#define LATER (FUTURE + 1)
#define FROM_COMMAND (CMD + 1)
#define KEYWORD switch (0) case 0: default:
#define OPEN {
#define CLOSE }
#define SCOPE namespace
#define BAD_PARENS (
#define BAD_BRACKETS ]
#define STRAY @
// Keep this outside the attribute-only proof, even with A6 enabled.
#define EXTENSION __attribute__((const)) int
#define UNSAFE _Pragma("push_macro")
#define PASTED(x) x ## u
#define STRINGIFIED(x) #x
#define KIND(x)
#define ARITY(x,y)
#define RENAMED(y)
#define VARIADIC(x,...)
#define BAD_LIVE
#define MULTIPLE
#elif 0
#define MULTIPLE namespace evil {
#else
#define SIMPLE
#define PAIR(x,y) (x)
#define ZERO()
#define INDIRECT
#define LATER
#define FROM_COMMAND
#define KEYWORD
#define OPEN
#define CLOSE
#define SCOPE
#define BAD_PARENS
#define BAD_BRACKETS
#define STRAY
#define EXTENSION
#define UNSAFE
#define PASTED(x)
#define STRINGIFIED(x)
#define KIND
#define ARITY(x)
#define RENAMED(x)
#define VARIADIC(x)
#define BAD_LIVE namespace evil {
#define MULTIPLE
#endif
#define FUTURE namespace nested {
#define default namespace changed {
#define CALLER INDIRECT other
#define LIVE_ALIAS BAD_LIVE
