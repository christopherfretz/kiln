// list old neu h mv::h
namespace old { constexpr int h(int) { return 1; } }
namespace neu { namespace mv { using ::old::h; } }
namespace neu { constexpr int h(long) { return 7; } }
namespace old { namespace mv { using ::old::h; } }
static_assert(old::mv::h(1L) == 1);
