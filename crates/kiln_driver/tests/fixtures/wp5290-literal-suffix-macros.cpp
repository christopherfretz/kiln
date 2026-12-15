// [cpp.concat] uses the raw argument. [lex.ppnumber] permits the suffix,
// while a pasted identifier may expand again under [cpp.rescan].
#define SUFFIX(c) c ## UL
#define NUMBER (SUFFIX(18446744073709551615))
#define NUMBER_ALIAS NUMBER
#define DIRECT_NUMBER SUFFIX(42)
#define R_TWICE (SUFFIX(1) + SUFFIX(2))
#define DIGRAPH(c) c %:%: ULL
#define DIGRAPH_NUMBER DIGRAPH(42)
#define PARAMETER(x) SUFFIX(x)
#define IDENTIFIER SUFFIX(name)
#define nameUL namespace pasted {
#define ARG_MACRO 42
#define UNEXPANDED SUFFIX(ARG_MACRO)
#define EMPTY SUFFIX()
#define MULTI_TOKEN SUFFIX(1 + 2)
#define TWO_ARGS(c, unused) c ## UL
#define TWO_ARGS_CALL TWO_ARGS(42, 0)
#define REPEATED_ARG(c) c ## UL + c
#define REPEATED_CALL REPEATED_ARG(42)
#define KEYWORD(c) c ## e
#define KEYWORD_RESULT KEYWORD(namespac)
#define PUNCTUATOR(c) c ## =
#define PUNCTUATOR_RESULT PUNCTUATOR(>)
#define GNU_COMMA(head, rest...) head , ## rest
#define GNU_RESULT GNU_COMMA(1)
#define BAD_SCOPE namespace bad {
#define NON_NEUTRAL BAD_SCOPE IDENTIFIER
#define B undefined_x
#define A B
#define C A

#if 1
#define SAFE_ALTERNATE(c) c ## UL
#else
#define SAFE_ALTERNATE(c) c ## ULL
#endif
#define SAFE_ALTERNATE_CALL SAFE_ALTERNATE(42)
#define ALTERNATE_IDENTIFIER SAFE_ALTERNATE(name)

#define SKIPPED_HELPER(c) c ## UL
#define MALFORMED_HELPER(c) c ## UL
#if 0
#define SKIPPED_HELPER(c) namespace unseen {
#define MALFORMED_HELPER(c c ## ULL
#define SKIPPED_ROOT namespace unseen {
#endif
#define SKIPPED_ROOT SAFE_ALTERNATE_CALL
#define FROM_SKIPPED_HELPER SKIPPED_HELPER(42)
#define FROM_MALFORMED_HELPER MALFORMED_HELPER(42)

#define REDEFINED(c) c ## UL
#undef REDEFINED
#define REDEFINED(c) c ## ULL
#define REDEFINED_NUMBER REDEFINED(42)
#define MIXED(c) c ## UL
#undef MIXED
#define MIXED(c) c ## e
#define MIXED_NUMBER MIXED(42)

#define PUSHED(c) c ## UL
#pragma push_macro("PUSHED")
#pragma pop_macro("PUSHED")
#define FROM_PUSHED PUSHED(42)

static_assert(NUMBER_ALIAS == 18446744073709551615ULL);
static_assert(DIRECT_NUMBER == 42 && DIGRAPH_NUMBER == 42);
static_assert(R_TWICE == 3);
static_assert(MULTI_TOKEN == 3 && TWO_ARGS_CALL == 42 && REPEATED_CALL == 84);
static_assert(2 PUNCTUATOR_RESULT 1);
static_assert(GNU_RESULT == 1 && REDEFINED_NUMBER == 42 && SAFE_ALTERNATE_CALL == 42);
IDENTIFIER
int witnessed_identifier_rescan;
}
KEYWORD_RESULT rescanned_keyword { int witnessed_keyword; }
static_assert(sizeof(pasted::witnessed_identifier_rescan) > 0);
static_assert(sizeof(rescanned_keyword::witnessed_keyword) > 0);
