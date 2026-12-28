#include <stdbool.h>
#include <stddef.h>

const unsigned char *_Nonnull repoman_splash(size_t *_Nonnull length);

void repoman_event(const char *_Nonnull message);
char *_Nonnull repoman_suggest(const char *_Nonnull source, bool worktree);
void repoman_release_suggestion(char *_Nonnull result);
