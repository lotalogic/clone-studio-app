/****************************************************************************
**
** Copyright (C) 2026 Vince Ricosti
** Contact: https://https://lotalogic.com/#contact
**
** This file is part of Clone Studio.
**
** $CS_BEGIN_LICENSE:AGPL$
** Commercial License Usage
** Licensees holding a valid commercial Clone Studio license may use this
** file in accordance with the commercial license agreement provided with
** the Software or, alternatively, in accordance with the terms contained
** in a written agreement between you and the copyright holder. For
** licensing terms and conditions see the file COMMERCIAL.md.
**
** GNU Affero General Public License Usage
** Alternatively, this file may be used under the terms of the GNU Affero
** General Public License version 3 as published by the Free Software
** Foundation and appearing in the file LICENSE included in the packaging
** of this file. Please review the following information to ensure the
** GNU Affero General Public License version 3 requirements will be met:
** https://www.gnu.org/licenses/agpl-3.0.html.
**
** SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-CloneStudio-Commercial
** $CS_END_LICENSE$
**
****************************************************************************/

import {useCallback, useEffect, useId, useState} from 'react';
import {
  listAudioDevices,
  playTestSound,
  untilPlaybackEnds,
  setAudioDevices,
  type AudioDevice,
  type AudioDevices,
  type Settings,
} from '../lib/api';
import {currentFirst} from '../lib/devices';
import {DeviceFallbackNotice} from './DeviceFallbackNotice';
import {errorMessage} from '../lib/format';
import {useMonitor} from '../lib/hooks';
import {strings} from '../i18n';
import {Icon, Spinner} from './Icon';
import {OutputVolume} from './OutputVolume';
import {LevelMeter} from './LevelMeter';
import {Notice} from './Notice';

const t = strings.audio;

/** How long the test button stays in its "playing" state. */
const TEST_SOUND_MS = 1500;

function DeviceSelect({
  label,
  devices,
  value,
  onChange,
  disabled,
}: {
  label: string;
  devices: AudioDevice[];
  value: string | null;
  onChange: (id: string | null) => void;
  disabled: boolean;
}) {
  const id = useId();
  const fallback = devices.find((d) => d.isDefault);
  // A saved device that is unplugged now still shows, so the choice is visible.
  const missing = value !== null && !devices.some((d) => d.id === value);
  return (
    <div className="field">
      <label htmlFor={id}>{label}</label>
      <select
        id={id}
        value={value ?? ''}
        disabled={disabled}
        onChange={(e) => onChange(e.target.value || null)}>
        <option value="">
          {fallback ? t.systemDefaultNamed(fallback.name) : t.systemDefault}
        </option>
        {missing && <option value={value}>{value}</option>}
        {currentFirst(devices, value).map((d) => (
          <option key={d.id} value={d.id}>
            {d.name}
          </option>
        ))}
      </select>
    </div>
  );
}

/**
 * Device selectors, live microphone meter and test sound. Runs the level
 * monitor while mounted.
 */
export function AudioSettings({
  settings,
  onSaved,
}: {
  settings: Settings;
  onSaved?: () => void;
}) {
  const [devices, setDevices] = useState<AudioDevices | null>(null);
  const [devicesError, setDevicesError] = useState<string | null>(null);
  const [input, setInput] = useState(settings.inputDeviceId);
  const [output, setOutput] = useState(settings.outputDeviceId);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [testing, setTesting] = useState(false);
  const [testError, setTestError] = useState<string | null>(null);
  const monitor = useMonitor(true);

  const loadDevices = useCallback(() => {
    setDevicesError(null);
    listAudioDevices()
      .then((d) => {
        setDevices(d);
        setDevicesError(null);
      })
      .catch((e) => setDevicesError(errorMessage(e)));
  }, []);
  useEffect(loadDevices, [loadDevices]);

  const save = (nextInput: string | null, nextOutput: string | null) => {
    setInput(nextInput);
    setOutput(nextOutput);
    setSaveError(null);
    setAudioDevices(nextInput, nextOutput)
      .then(() => onSaved?.())
      .catch((e) => setSaveError(errorMessage(e)));
  };

  const testSound = () => {
    setTesting(true);
    setTestError(null);
    // Shown as playing until that sound really ended.
    untilPlaybackEnds(playTestSound, TEST_SOUND_MS * 4)
      .catch((e) => setTestError(errorMessage(e)))
      .finally(() => setTesting(false));
  };

  return (
    <div className="audio-settings">
      {devicesError && (
        <Notice
          tone="error"
          title={t.devicesError}
          action={
            <button type="button" className="button" onClick={loadDevices}>
              {strings.common.retry}
            </button>
          }>
          {devicesError}
        </Notice>
      )}

      <DeviceFallbackNotice />

      <DeviceSelect
        label={t.input}
        devices={devices?.inputs ?? []}
        value={input}
        disabled={!devices}
        onChange={(id) => save(id, output)}
      />

      <div className="field">
        <span className="field-label" aria-hidden="true">
          {t.meterLabel}
        </span>
        <LevelMeter />
        {monitor.error && (
          <Notice
            tone="error"
            title={t.monitorError}
            action={
              <button type="button" className="button" onClick={monitor.retry}>
                {strings.common.retry}
              </button>
            }>
            {monitor.error}
          </Notice>
        )}
      </div>

      <div className="field-with-action">
        <DeviceSelect
          label={t.output}
          devices={devices?.outputs ?? []}
          value={output}
          disabled={!devices}
          onChange={(id) => save(input, id)}
        />
        <button
          type="button"
          className="button"
          onClick={testSound}
          disabled={testing}>
          {testing ? <Spinner size={16} /> : <Icon name="speaker" />}
          {testing ? t.testSoundPlaying : t.testSound}
        </button>
      </div>
      <OutputVolume />
      {testError && <Notice tone="error">{testError}</Notice>}
      {saveError && <Notice tone="error">{saveError}</Notice>}
    </div>
  );
}
