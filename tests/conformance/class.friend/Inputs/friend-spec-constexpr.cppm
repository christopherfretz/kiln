// Module `fsc`: friend-spec-constexpr-module-run.cpp.
export module fsc;
export {
#include "friend-spec-constexpr.h"
}
export inline constexpr int from_module = data(M<int>{4}) + now(M<int>{3});
