// list old neu h mv::h
namespace neu { constexpr int h(int) { return 1; } }
namespace neu { namespace mv { using ::neu::h; } }
namespace neu { constexpr int h(long) { return 7; } }
namespace neu { namespace mv { using ::neu::h; } }
static_assert(neu::mv::h(1L) == 7);
