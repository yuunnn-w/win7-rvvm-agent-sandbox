// SPDX-License-Identifier: GPL-3.0-only
/*
 * Thin ownership-aware adapter between safe control-plane wrappers and RVVM.
 * This file is GPL-3.0-only; included RVVM headers retain their own licenses.
 */
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <rvvm/rvvm.h>
#include <rvvm/rvvm_board.h>
#include <rvvm/rvvm_blk.h>
#include "devices/ns16550a.h"
#include "devices/rtl8169.h"
#include "devices/tap_api.h"
#include "util/blk_io.h"
#include "util/rvtimer.h"
#include "util/spinlock.h"
#include "util/utils.h"

static volatile int agent_io_error;

static void agent_record_io_error(void)
{
    __sync_lock_test_and_set(&agent_io_error, 1);
}

bool agent_shim_had_io_error(void)
{
    return __sync_add_and_fetch(&agent_io_error, 0) != 0;
}

void agent_shim_reset_io_error(void)
{
    __sync_lock_test_and_set(&agent_io_error, 0);
}

bool agent_board_init(rvvm_machine_t *vm)
{
    return vm && rvvm_board_riscv_virt_init(vm, false);
}

bool agent_serial_stdio_init(rvvm_machine_t *vm)
{
    return vm && ns16550a_init_term_auto(vm) != NULL;
}

typedef struct {
    chardev_t base;
    rvfile_t *file;
    uint64_t offset;
    uint64_t limit;
    bool limit_reported;
    spinlock_t lock;
} agent_file_chardev_t;

static uint32_t agent_file_poll(chardev_t *dev)
{
    (void)dev;
    return CHARDEV_TX;
}

static size_t agent_file_write(chardev_t *dev, const void *buffer, size_t size)
{
    agent_file_chardev_t *serial = (agent_file_chardev_t *)dev;
    spin_lock(&serial->lock);
    if (serial->offset < serial->limit) {
        uint64_t remaining = serial->limit - serial->offset;
        size_t allowed = remaining < size ? (size_t)remaining : size;
        size_t written = rvwrite(serial->file, buffer, allowed, serial->offset);
        serial->offset += written;
        if (written != allowed) {
            agent_record_io_error();
            rvvm_error("Failed to write bounded serial log");
        }
    }
    if (serial->offset >= serial->limit && !serial->limit_reported) {
        serial->limit_reported = true;
        /* Keep the hard limit: report truncation on the host diagnostic stream. */
        rvvm_warn("Serial log limit reached; further output is discarded");
    }
    spin_unlock(&serial->lock);
    /* The guest must never block because a diagnostic sink is full. */
    return size;
}

static void agent_file_remove(chardev_t *dev)
{
    agent_file_chardev_t *serial = (agent_file_chardev_t *)dev;
    if (serial->file) {
        if (!rvfsync(serial->file)) agent_record_io_error();
        rvclose(serial->file);
        serial->file = NULL;
    }
    free(serial);
}

bool agent_serial_file_init(rvvm_machine_t *vm, const char *path, uint64_t limit)
{
    if (!vm || !path) return false;
    agent_file_chardev_t *serial = safe_new_obj(agent_file_chardev_t);
    // The log of the *previous* run of this same disk is closed when its process is reclaimed,
    // and Windows can lag a few hundred milliseconds behind that. Retrying here is what keeps a
    // `start` immediately after `stop` from failing with an opaque backend error; the CLI matrix
    // saw exactly that. Bounded, and the error is still reported if it never clears.
    for (int attempt = 0; attempt < 20 && !serial->file; ++attempt) {
        serial->file = rvopen(path, RVFILE_RW | RVFILE_CREAT | RVFILE_TRUNC);
        if (serial->file) break;
        // A log written by the previous run of this same disk may still be closing, or being
        // scanned by the OS. Waiting is cheap; failing a VM start over a diagnostic sink is not.
        sleep_ms(500);
    }
    if (!serial->file) {
        // Last resort: keep going without truncating. The console of a running VM matters more
        // than a clean log file, and appending still captures everything from this boot.
        serial->file = rvopen(path, RVFILE_RW | RVFILE_CREAT);
        if (serial->file) {
            serial->offset = rvfilesize(serial->file);
            rvvm_warn("Serial log %s is busy; appending from offset %llu instead of truncating",
                      path, (unsigned long long)serial->offset);
        }
    }
    if (!serial->file) {
        free(serial);
        return false;
    }
    serial->limit = limit ? limit : UINT64_MAX;
    spin_init(&serial->lock);
    serial->base.poll = agent_file_poll;
    serial->base.write = agent_file_write;
    serial->base.remove = agent_file_remove;
    if (!rvvm_ns16550a_init(vm, &serial->base, 0x10000000UL, 0, NULL, 0)) {
        agent_file_remove(&serial->base);
        return false;
    }
    return true;
}

bool agent_disk_init(rvvm_machine_t *vm, const char *path)
{
    if (!vm || !path) return false;
    rvvm_blk_dev_t *blk = rvvm_blk_open(path, "raw", RVVM_BLK_RW | RVVM_BLK_EXCL | RVVM_BLK_SYNC);
    if (!blk) return false;
    if (!rvvm_nvme_init(vm, blk, RVVM_PCI_ADDR_ANY)) {
        rvvm_blk_close(blk);
        return false;
    }
    return true;
}

bool agent_net_init(rvvm_machine_t *vm, uint16_t control_port)
{
    char forward[96];
    if (!vm || !control_port) return false;
    /* The management channel is local-only and independent of guest SSH. */
    snprintf(forward, sizeof(forward), "tcp/127.0.0.1:%u=18773", control_port);
    tap_dev_t *tap = tap_open();
    if (!tap) return false;
    if (!tap_portfwd(tap, forward)) {
        tap_close(tap);
        return false;
    }
    if (!rvvm_rtl8169_init(vm, tap, RVVM_PCI_ADDR_ANY)) {
        tap_close(tap);
        return false;
    }
    return true;
}

const char *agent_rvvm_pinned_commit(void)
{
    return "abb3ace2cd5a8ed7be00394212551abd630745e1";
}
