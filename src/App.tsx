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

import {useCallback, useEffect, useRef, useState} from 'react';
import {
  finishSetupWizard,
  setAssistantDeclined,
  getAppState,
  getAssistantReady,
  listModels,
  listSttModels,
  listVoices,
  onInitReplay,
  onOpenProjects,
  onShowView,
  onVoiceAdded,
  onVoiceModelsChanged,
  onSttModelsChanged,
  onVoicesChanged,
  onSettingsChanged,
  type AppState,
  type ModelInfo,
  type SttModelInfo,
  type Voice,
  getStageInstallShown,
  onStageInstallShown,
} from './lib/api';
import {errorMessage} from './lib/format';
import {launchDestination} from './lib/launch';
import {useBackendEvent, type BusyReason} from './lib/hooks';
import {SettingsBrowser, SettingsSectionView} from './screens/settings/SettingsForm';
import {AudioSettings} from './components/AudioSettings';
import {sectionLabel} from './screens/settings/settingText';
import {Icon, Spinner} from './components/Icon';
import {IgnoredLine} from './components/IgnoredLine';
import {DeviceFallbackNotice} from './components/DeviceFallbackNotice';
import {Modal} from './components/Modal';
import {Notice} from './components/Notice';
import {Rail, type Destination, type ModelsSection} from './components/Rail';
import {StepIndicator} from './components/StepIndicator';
import {ArtifactsScreen} from './screens/ArtifactsScreen';
import {ProjectsScreen} from './screens/ProjectsScreen';
import {AssistantScreen, type ViewRequest} from './screens/assistant/AssistantScreen';
import {CloneRequestBanner} from './screens/assistant/CloneRequestBanner';
import {CloneRequestDialog} from './screens/assistant/CloneRequestDialog';
import {
  ModelInstallBanner,
  ModelInstallDialog,
  useModelInstallRequest,
} from './screens/assistant/ModelInstallRequest';
import {
  useVoiceDeletion,
  VoiceDeletionBanner,
  VoiceDeletionDialog,
} from './screens/assistant/VoiceDeletion';
import {
  ModelRemovalBanner,
  ModelRemovalDialog,
  useModelRemoval,
} from './screens/assistant/ModelRemoval';
import {
  ModelEntryBanner,
  ModelEntryDialog,
  useModelEntryRequest,
} from './screens/assistant/ModelEntryRequest';
import {useCloneRequests} from './screens/assistant/useCloneRequests';
import {useHandsFree} from './screens/assistant/useHandsFree';
import {AudioCheckScreen} from './screens/AudioCheckScreen';
import {GenerateScreen} from './screens/GenerateScreen';
import {ModelsScreen} from './screens/models/ModelsScreen';
import {SettingsProvider} from './screens/settings/SettingsContext';
import {SetupScreen} from './screens/SetupScreen';
import {AssistantStepScreen, prepareIntro, type AssistantStepEnd} from './screens/AssistantStepScreen';
import {VoicesScreen} from './screens/VoicesScreen';
import {FirstRunBanner} from './components/FirstRunBanner';
import {strings} from './i18n';
import {LanguageChooser, useUiLanguageReload} from './components/LanguageChooser';
import './styles.css';

type View =
  | {name: 'loading'}
  | {name: 'load-error'; error: string}
  | {name: 'setup' | 'audio' | 'assistant' | 'shell'};

const setupDone = (s: AppState) => s.setup.voiceModelReady && s.setup.whisperModelReady;

const NOT_BUSY: Record<Destination, BusyReason | null> = {
  voices: null,
  generate: null,
  models: null,
  // Never busy: hands-free turns come and go by themselves, and the stage
  // keeps its own state; an approval runs in the dialog.
  assistant: null,
  // Never busy: a resume is one quick call.
  projects: null,
  // Never busy: it only reads.
  artifacts: null,
};

export default function App() {
  const [state, setState] = useState<AppState | null>(null);
  const [voices, setVoices] = useState<Voice[]>([]);
  const [models, setModels] = useState<ModelInfo[]>([]);
  const [sttModels, setSttModels] = useState<SttModelInfo[]>([]);
  const [view, setView] = useState<View>({name: 'loading'});
  useUiLanguageReload();
  const [destination, setDestination] = useState<Destination>('voices');
  const [modelsSection, setModelsSection] = useState<ModelsSection>('tts');
  const [selectedVoiceId, setSelectedVoiceId] = useState<string | null>(null);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [busy, setBusy] = useState(NOT_BUSY);
  const [blocked, setBlocked] = useState<BusyReason | null>(null);
  /** Bumped to open the assistant's settings tab from elsewhere. */
  const [assistantSettingsRequest, setAssistantSettingsRequest] = useState(0);
  /** A view the assistant asked to show ("Nova, affiche les réglages"). */
  const [viewRequest, setViewRequest] = useState<ViewRequest | null>(null);
  /** Agents' clone requests, answered from any screen. */
  const clones = useCloneRequests();
  /** Hands-free listening, shown on the rail from every destination. */
  const handsFree = useHandsFree();
  /**
   * The stage is on screen (Assistant, Conversation): its trusted cards show
   * the pending requests, so the banners leave those to it.
   */
  /** Incremented whenever the user clicks Projects, so the list view always opens. */
  const [projectsResetKey, setProjectsResetKey] = useState(0);
  const [stageShown, setStageShown] = useState(false);
  /** The model whose install a stage step shows (its banner steps aside then). */
  const [stageInstall, setStageInstall] = useState<string | null>(null);
  // The Assistant page's line is generated while the Audio step is open
  // (the voice model is installed by then), so that the page speaks at once.
  const introStarted = useRef(false);
  useEffect(() => {
    if (view.name !== 'audio' || introStarted.current) return;
    introStarted.current = true;
    prepareIntro();
  }, [view.name]);
  useEffect(() => {
    getStageInstallShown()
      .then(setStageInstall)
      .catch((e) => console.error('getStageInstallShown failed', e));
  }, []);
  useBackendEvent(onStageInstallShown, setStageInstall);

  const refresh = useCallback(
    () =>
      getAppState().then((s) => {
        setState(s);
        return s;
      }),
    [],
  );

  const reloadVoices = useCallback(
    () =>
      listVoices().then((list) => {
        setVoices(list);
      }),
    [],
  );

  // Keep an older list request from overwriting a completed install or removal.
  const modelRevision = useRef(0);
  useBackendEvent(onVoiceModelsChanged, (list) => {
    modelRevision.current++;
    setModels(list);
  });
  const reloadModels = useCallback(async () => {
    const revision = modelRevision.current;
    const list = await listModels();
    if (revision === modelRevision.current) setModels(list);
  }, []);
  /**
   * Not needed to start: the list only names models and the Models screen
   * loads it again, with its own error.
   */
  const sttRevision = useRef(0);
  useBackendEvent(onSttModelsChanged, (list) => {
    sttRevision.current++;
    setSttModels(list);
  });
  const reloadSttModels = useCallback(async () => {
    const revision = sttRevision.current;
    try {
      const list = await listSttModels();
      if (revision === sttRevision.current) setSttModels(list);
    } catch (e) {
      console.error('listSttModels failed', e);
    }
  }, []);

  /**
   * A voice was created, renamed or deleted. Creating one also changes
   * `settings.lastModelId`, which the next "New voice" preselects.
   */
  const voicesChanged = useCallback(
    () => Promise.all([reloadVoices(), refresh()]).then(() => {}),
    [reloadVoices, refresh],
  );

  // An approved clone request made a voice.
  useBackendEvent(onVoiceAdded, () => {
    voicesChanged().catch((e) => console.error('Reloading the voices failed', e));
  });
  // Voices deleted at the assistant's request, once the user confirmed.
  useBackendEvent(onVoicesChanged, () => {
    voicesChanged().catch((e) => console.error('Reloading the voices failed', e));
  });
  // A setting changed elsewhere (the stage, the assistant, a brain switch):
  // the app state mirrors some settings (the assistant's voice, the last
  // model), which the screens read to mark the one in use.
  useBackendEvent(onSettingsChanged, () => {
    refresh().catch((e) => console.error('Reloading the app state failed', e));
  });
  /** The assistant's requests to delete voices, answered from any screen. */
  const deletion = useVoiceDeletion(() => {});
  /** The assistant's requests to install a model, answered from any screen. */
  const modelInstalls = useModelInstallRequest(() => {
    Promise.all([reloadModels(), reloadSttModels(), refresh()]).catch((e) =>
      console.error('Reloading the models failed', e),
    );
  });

  /** The assistant's requests to remove a voice model, answered from any screen. */
  const modelRemoval = useModelRemoval(() => {
    reloadModels().catch((e) => console.error('Reloading the models failed', e));
  });

  /** The assistant's proposed catalogue entries, answered from any screen. */
  const modelEntries = useModelEntryRequest(() => {
    reloadModels().catch((e) => console.error('Reloading the models failed', e));
  });

  /** Only the latest load may route (a retry can overlap a slow one). */
  const loadId = useRef(0);
  /**
   * A destination was chosen while the app loaded (the assistant's
   * `show_view`): the launch rule leaves it alone.
   */
  const routedWhileLoading = useRef(false);

  const start = useCallback(() => {
    const id = ++loadId.current;
    setView({name: 'loading'});
    routedWhileLoading.current = false;
    void reloadSttModels();
    // Asked before the shell is shown, so the window opens once on its
    // destination: no Generate first and the Assistant a moment later. The
    // backend answers from what it knows now (a vendor CLI not checked yet
    // counts as ready, as for the microphone at launch), without waiting.
    const assistantReady = getAssistantReady().catch((e) => {
      console.error('getAssistantReady failed', e);
      return false;
    });
    Promise.all([refresh(), listVoices(), reloadModels(), assistantReady])
      .then(([s, list, , ready]) => {
        if (id !== loadId.current) return;
        setVoices(list);
        setSelectedVoiceId(s.settings.lastVoiceId);
        // Setup comes first whenever something is missing, even after the
        // first launch (a deleted model, say).
        // "Rejouer l'initialisation" shows the wizard again too.
        if (!setupDone(s) || s.settings.initWizard) {
          setView({name: 'setup'});
          return;
        }
        const d = launchDestination({
          assistantReady: ready,
          hasVoices: list.length > 0,
          alreadyChosen: routedWhileLoading.current,
        });
        if (d) setDestination(d);
        setView({name: 'shell'});
      })
      .catch((e) => {
        if (id === loadId.current) setView({name: 'load-error', error: errorMessage(e)});
      });
  }, [refresh, reloadModels, reloadSttModels]);

  // "Rejouer l'initialisation": load again; the wizard comes first.
  useBackendEvent(onInitReplay, () => start());

  // Once, even under StrictMode's double effect run.
  const started = useRef(false);
  useEffect(() => {
    if (started.current) return;
    started.current = true;
    start();
  }, [start]);

  const reportBusy = (d: Destination, reason: BusyReason | null) =>
    setBusy((prev) => (prev[d] === reason ? prev : {...prev, [d]: reason}));
  const reportVoicesBusy = useCallback((r: BusyReason | null) => reportBusy('voices', r), []);
  const reportGenerateBusy = useCallback((r: BusyReason | null) => reportBusy('generate', r), []);

  /** Leaving mid-operation would lose a take or hide work: say why not. */
  const guard = (go: () => void) => {
    const reason = busy[destination];
    if (reason) setBlocked(reason);
    else go();
  };

  const navigate = (d: Destination) => {
    if (d === 'projects') {
      if (d === destination) {
        setProjectsResetKey((n) => n + 1);
      } else {
        guard(() => {
          setProjectsResetKey((n) => n + 1);
          setDestination(d);
        });
      }
      return;
    }
    if (d !== destination) guard(() => setDestination(d));
  };

  /** A category of the Models destination, from its entries on the rail. */
  const navigateModels = (section: ModelsSection) => {
    if (destination === 'models') setModelsSection(section);
    else
      guard(() => {
        setModelsSection(section);
        setDestination('models');
      });
  };

  /** The microphone is taken: nothing may play or cover the Stop button. */
  const recording = Object.values(busy).includes('recording');

  // The assistant asked for a view: never over work in progress elsewhere
  // (a voice request has no business opening a "busy" dialog).
  useBackendEvent(onShowView, ({view: shown, section}) => {
    // A section is asked for by the user's own click (a "enter the token"
    // button): it goes, unless the microphone records.
    if (recording || (!section && destination !== 'assistant' && busy[destination])) return;
    routedWhileLoading.current = true;
    setDestination('assistant');
    setViewRequest((prev) => ({view: shown, section, n: (prev?.n ?? 0) + 1}));
    // The wizard's brain choice sent the user to Settings (a provider that
    // needs a key): the wizard ends there, the setup goes on in the tab.
    if (view.name === 'assistant' && shown === 'settings') endWizard('settings');
  });

  useBackendEvent(onOpenProjects, () => {
    if (recording) return;
    routedWhileLoading.current = true;
    setDestination('projects');
  });

  /** The wizard's last page was answered: the app, where it leads. */
  const endWizard = (end: AssistantStepEnd) => {
    finishSetupWizard()
      .then(refresh)
      .catch((e) => console.error('finishSetupWizard failed', e))
      .finally(() => {
        setDestination(end === 'declined' ? 'voices' : 'assistant');
        setView({name: 'shell'});
      });
  };

  /** The Assistant opened after "not now": the user wants it now. */
  const undecline = useCallback(
    () =>
      setAssistantDeclined(false)
        .then(refresh)
        .then(() => {}),
    [refresh],
  );

  const selectedVoice =
    voices.find((v) => v.id === selectedVoiceId) ??
    // Voices are newest first.
    voices[0] ??
    null;

  const loading = (
    <div className="centered" role="status">
      <Spinner size={24} />
      <span>{strings.app.loading}</span>
    </div>
  );

  if (view.name === 'loading' || (!state && view.name !== 'load-error')) {
    return <div className="app">{loading}</div>;
  }

  if (view.name === 'load-error' || !state) {
    return (
      <div className="app">
        <div className="centered">
          <Notice
            tone="error"
            title={strings.app.loadErrorTitle}
            action={
              <button type="button" className="button" onClick={start}>
                {strings.app.retry}
              </button>
            }>
            {view.name === 'load-error' ? view.error : null}
          </Notice>
        </div>
      </div>
    );
  }

  if (view.name === 'setup' || view.name === 'audio' || view.name === 'assistant') {
    return (
      <div className="app app-wizard">
        <header className="topbar">
          <span className="brand">
            <span className="brand-mark" aria-hidden="true">
              <Icon name="mic" size={16} />
            </span>
            {strings.app.name}
          </span>
          <StepIndicator current={view.name} />
          {/* First, since everything after it is text: preselected from the OS. */}
          <LanguageChooser compact />

        </header>
        <main className="main">
          <FirstRunBanner />
          {view.name === 'setup' ? (
            <SetupScreen
              setup={state.setup}
              sttModel={sttModels.find((model) => model.active)}
              onDone={() =>
                // Setup installs the first voice model and speech recognition: the model lists changed.
                Promise.all([refresh(), reloadModels(), reloadSttModels(), reloadVoices()])
                  .then(() => setView({name: 'audio'}))
                  .catch((e) => setView({name: 'load-error', error: errorMessage(e)}))
              }
            />
          ) : view.name === 'audio' ? (
            <AudioCheckScreen
              settings={state.settings}
              onSaved={() => void refresh()}
              onDone={() => setView({name: 'assistant'})}
            />
          ) : (
            <AssistantStepScreen voices={voices} handsFree={handsFree} onFinish={endWizard} />
          )}
        </main>
      </div>
    );
  }

  return (
    <SettingsProvider voices={voices} models={models}>
    <div className="app app-shell">
      <Rail
        current={destination}
        modelsSection={modelsSection}
        onModelsSection={navigateModels}
        pendingRequests={clones.pending.length}
        handsFree={handsFree.status}
        onNavigate={navigate}
        onAudioSettings={() => guard(() => setSettingsOpen(true))}
      />
      {/* The destinations stay mounted, so a voice being created survives a
          look at Generate and back. Only the visible one may use the mic. */}
      <main className="main">
        <FirstRunBanner />
        <CloneRequestBanner
          clones={clones}
          voices={voices}
          recording={recording}
          stageShowsRequests={stageShown && destination === 'assistant'}
        />
        <VoiceDeletionBanner
          deletion={deletion}
          recording={recording}
          stageShowsRequests={stageShown && destination === 'assistant'}
        />
        <ModelInstallBanner
          installs={modelInstalls}
          recording={recording}
          stageShowsRequests={stageShown && destination === 'assistant'}
          stageInstall={stageShown && destination === 'assistant' ? stageInstall : null}
        />
        <IgnoredLine hidden={stageShown && destination === 'assistant'} />
        <DeviceFallbackNotice />
        <ModelRemovalBanner
          removal={modelRemoval}
          recording={recording}
          stageShowsRequests={stageShown && destination === 'assistant'}
        />
        <ModelEntryBanner
          entries={modelEntries}
          recording={recording}
          stageShowsRequests={stageShown && destination === 'assistant'}
        />
        <div className="destination" hidden={destination !== 'voices'}>
          <VoicesScreen
            voices={voices}
            models={models}
            sttModels={sttModels}
            lastModelId={state.settings.lastModelId}
            assistantVoiceId={state.settings.assistantVoiceId ?? null}
            // The settings dialog runs its own microphone monitor.
            active={destination === 'voices' && !settingsOpen}
            onBusy={reportVoicesBusy}
            onVoicesChanged={voicesChanged}
            onModelsChanged={setModels}
            onGenerate={(voice) => {
              setSelectedVoiceId(voice.id);
              setDestination('generate');
            }}
            onShowConversation={() => {
              setDestination('assistant');
              setViewRequest((prev) => ({view: 'voice', n: (prev?.n ?? 0) + 1}));
            }}
          />
        </div>
        <div className="destination" hidden={destination !== 'generate'}>
          <GenerateScreen
            voices={voices}
            voice={selectedVoice}
            models={models}
            sttModels={sttModels}
            onSelectVoice={setSelectedVoiceId}
            active={destination === 'generate'}
            onBusy={reportGenerateBusy}
            onGoToVoices={() => setDestination('voices')}
          />
        </div>
        <div className="destination" hidden={destination !== 'models'}>
          <ModelsScreen
            // The settings dialog runs its own microphone monitor.
            active={destination === 'models' && !settingsOpen}
            section={modelsSection}
            models={models}
            sttModels={sttModels}
            lastModelId={state.settings.lastModelId}
            voices={voices}
            assistantVoiceId={state.settings.assistantVoiceId ?? null}
            onModelsChanged={setModels}
            reloadModels={reloadModels}
            onSttModelsChanged={setSttModels}
            onSettingsChanged={refresh}
            onOpenAssistantSettings={() =>
              guard(() => {
                setAssistantSettingsRequest((n) => n + 1);
                setDestination('assistant');
              })
            }
          />
        </div>
        <div className="destination" hidden={destination !== 'assistant'}>
          <AssistantScreen
            // The settings dialog runs its own microphone monitor.
            active={destination === 'assistant' && !settingsOpen}
            canTranscribe={sttModels.some(m => m.installed)}
            onOpenModels={() => navigate('models')}
            clones={clones}
            models={models}
            voices={voices}
            settingsRequest={assistantSettingsRequest}
            viewRequest={viewRequest}
            handsFree={handsFree}
            onStageShown={setStageShown}
            declined={state.settings.assistantDeclined}
            onUndecline={undecline}
            renderAction={(action, nav) => {
              if (action === 'voices') {
                return (
                  <VoicesScreen
                    voices={voices}
                    models={models}
                    sttModels={sttModels}
                    lastModelId={state.settings.lastModelId}
                    assistantVoiceId={state.settings.assistantVoiceId ?? null}
                    active={destination === 'assistant' && !settingsOpen}
                    onBusy={reportVoicesBusy}
                    onVoicesChanged={voicesChanged}
                    onModelsChanged={setModels}
                    onGenerate={(voice) => {
                      setSelectedVoiceId(voice.id);
                      nav.open('generate');
                    }}
                    onShowConversation={nav.close}
                  />
                );
              }
              if (action === 'generate') {
                return (
                  <GenerateScreen
                    voices={voices}
                    voice={selectedVoice}
                    models={models}
                    sttModels={sttModels}
                    onSelectVoice={setSelectedVoiceId}
                    active={destination === 'assistant' && !settingsOpen}
                    onBusy={reportGenerateBusy}
                    onGoToVoices={() => nav.open('voices')}
                  />
                );
              }
              return (
                <ProjectsScreen
                  active={destination === 'assistant' && !settingsOpen}
                  onResumed={nav.close}
                />
              );
            }}
          />
        </div>
        <div className="destination" hidden={destination !== 'projects'}>
          <ProjectsScreen
            active={destination === 'projects'}
            resetKey={projectsResetKey}
            onResumed={() => navigate('assistant')}
          />
        </div>
        <div className="destination" hidden={destination !== 'artifacts'}>
          <ArtifactsScreen active={destination === 'artifacts'} />
        </div>
      </main>

      <VoiceDeletionDialog deletion={deletion} />
      <ModelInstallDialog installs={modelInstalls} />
      <ModelRemovalDialog removal={modelRemoval} />
      <ModelEntryDialog entries={modelEntries} />

      <CloneRequestDialog
        clones={clones}
        models={models}
        voices={voices}
        assistantVoiceId={state.settings.assistantVoiceId ?? null}
        canListen={!recording}
        onOpenVoices={() => navigate('voices')}
      />

      {settingsOpen && (
        <Modal title={strings.uiLanguage.settingsTitle} onClose={() => setSettingsOpen(false)}>
          <SettingsBrowser renderSection={(section) => section.id === 'audio' ? (
            <section className="settings-section" data-section="audio">
              <h2 className="section-title">{strings.audio.settingsTitle}</h2>
              <AudioSettings settings={state.settings} onSaved={() => void refresh()} />
            </section>
          ) : section.id === 'interface' ? <LanguageChooser /> : section.group === 'connections' ? <details className="settings-provider"><summary>{sectionLabel(section)}</summary><SettingsSectionView section={section} /></details> : <SettingsSectionView section={section} />} />
        </Modal>
      )}

      {blocked && (
        <Modal
          title={strings.nav.busyTitle}
          onClose={() => setBlocked(null)}
          actions={
            <button
              type="button"
              className="button button-primary"
              onClick={() => setBlocked(null)}
              autoFocus>
              {strings.common.ok}
            </button>
          }>
          <p>{strings.nav.busy[blocked]}</p>
        </Modal>
      )}
    </div>
    </SettingsProvider>
  );
}
