// list old neu h mv::h
namespace old { constexpr int h(int) { return 1; } }
namespace old { inline namespace v1 { constexpr int h(long) { return 7; } } }
namespace neu { namespace mv { using ::old::h; } }
namespace old { namespace mv { using ::old::h; } }
