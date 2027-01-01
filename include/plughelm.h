#ifndef PLUGHELM_H
#define PLUGHELM_H

#include <stddef.h>
#include <stdint.h>

#define PLUGHELM_ABI 1u
#define PLUGHELM_CONTROL_PROTOCOL 1u
#define PLUGHELM_CONTROL_MAX_LINE 65536u
#define PLUGHELM_START 1u
#define PLUGHELM_CALL 2u
#define PLUGHELM_STOP 3u

#define PLUGHELM_CONTROL_LIST "list"
#define PLUGHELM_CONTROL_START "start"
#define PLUGHELM_CONTROL_CALL "call"
#define PLUGHELM_CONTROL_STOP "stop"
#define PLUGHELM_CONTROL_EXIT "exit"

#define PLUGHELM_UI_OPEN "ui.open"
#define PLUGHELM_UI_CLOSE "ui.close"
#define PLUGHELM_UI_URL "ui.url"

typedef int32_t (*plughelm_entry)(uint32_t operation,
                                  const uint8_t *data,
                                  size_t size,
                                  uint8_t *output,
                                  size_t capacity,
                                  size_t *written);

#endif
