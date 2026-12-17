-- Composite & partial indexes for high-scale single-tenant filtering and fast task pruning

CREATE INDEX IF NOT EXISTS idx_devices_status_inform
    ON devices(status, last_inform_at DESC NULLS LAST, id DESC);

CREATE INDEX IF NOT EXISTS idx_devices_last_inform
    ON devices(last_inform_at DESC NULLS LAST, id DESC);

CREATE INDEX IF NOT EXISTS idx_devices_weak_rx
    ON devices(rx_power)
    WHERE rx_power < -25.0;

CREATE INDEX IF NOT EXISTS idx_tasks_device_created
    ON tasks(device_id, created_at DESC);

CREATE INDEX IF NOT EXISTS idx_tasks_finished_prune
    ON tasks(executed_at)
    WHERE status IN ('DONE', 'FAILED');
